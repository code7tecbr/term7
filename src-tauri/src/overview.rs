//! Visão geral das abas: o que o Claude de cada aba está fazendo agora, tirado
//! do fim do histórico da sessão (a mesma leitura do suggest.rs).

use serde::Serialize;
use serde_json::Value;
use tauri::State;

use crate::{pty::PtyState, suggest};

/// Corta textos longos: o card mostra uma linha, o popup algumas.
const MAX_TEXT: usize = 400;

#[derive(Serialize, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Activity {
    /// Última fala do Claude.
    Text { text: String },
    /// Ferramenta chamada depois da última fala, com o detalhe mais útil dela.
    Tool { name: String, detail: Option<String> },
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Peek {
    /// Processo do Claude: o socket das mensagens entre sessões leva esse número.
    pub pid: u32,
    /// Nome da sessão (o endereço do SendMessage) e o socket dela.
    pub name: Option<String>,
    pub socket: Option<String>,
    /// Pasta de config do Claude (CLAUDE_CONFIG_DIR ou ~/.claude): diz de qual conta é.
    pub config_dir: Option<String>,
    /// "orquestrador" ou "coordenador", pela skill que a sessão carregou.
    pub role: Option<&'static str>,
    pub activity: Option<Activity>,
    /// Mensagens trocadas com outras sessões, das mais antigas pras mais novas.
    pub messages: Vec<PeerMsg>,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct PeerMsg {
    /// true = esta sessão mandou; false = recebeu.
    pub out: bool,
    /// Socket ("uds:...") ou nome da outra sessão, como veio no histórico.
    pub peer: String,
    pub peer_name: Option<String>,
    pub summary: String,
    pub at: Option<String>,
}

/// Mensagem recebida de outra sessão, como o Claude grava no histórico.
pub(crate) struct PeerIn {
    pub from: String,
    pub name: Option<String>,
    pub body: String,
}

/// Só as últimas: o card mostra a mais recente de cada par de sessões.
const MAX_MESSAGES: usize = 40;

fn clip(text: &str) -> String {
    let text = text.trim();
    match text.char_indices().nth(MAX_TEXT) {
        Some((i, _)) => format!("{}…", &text[..i]),
        None => text.to_string(),
    }
}

fn first_line(text: &str) -> String {
    clip(text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or(""))
}

/// Pid no socket de uma sessão: "uds:/run/user/1000/cc-socks/78690.sock" -> 78690.
pub(crate) fn socket_pid(peer: &str) -> Option<u32> {
    peer.strip_prefix("uds:")?.rsplit('/').next()?.strip_suffix(".sock")?.parse().ok()
}

/// Destino legível: o socket vira "sessão <pid>" (o nome, quando dá, é trocado depois).
pub(crate) fn peer_label(peer: &str) -> String {
    socket_pid(peer).map_or_else(|| peer.to_string(), |pid| format!("sessão {pid}"))
}

fn attr(tag: &str, key: &str) -> Option<String> {
    let start = tag.find(&format!(" {key}=\""))? + key.len() + 3;
    let len = tag[start..].find('"')?;
    Some(tag[start..start + len].to_string())
}

/// `<cross-session-message from="..." from-name="...">texto</cross-session-message>`.
pub(crate) fn peer_message(text: &str) -> Option<PeerIn> {
    const OPEN: &str = "<cross-session-message";
    let start = text.find(OPEN)?;
    let tag_end = start + text[start..].find('>')?;
    let tag = &text[start..tag_end];
    let body_end = text[tag_end..].find("</cross-session-message>").map_or(text.len(), |i| tag_end + i);
    Some(PeerIn { from: attr(tag, "from")?, name: attr(tag, "from-name"), body: text[tag_end + 1..body_end].trim().to_string() })
}

/// O campo que melhor diz o que a ferramenta está fazendo (comando, arquivo, destino...).
fn tool_detail(name: &str, input: &Value) -> Option<String> {
    let field = |k: &str| input.get(k).and_then(Value::as_str).filter(|s| !s.trim().is_empty());
    let detail = match name {
        "SendMessage" => field("to").map(|to| format!("→ {}: {}", peer_label(to), field("summary").unwrap_or(""))),
        _ => ["description", "command", "file_path", "pattern", "url", "query", "prompt"]
            .iter()
            .find_map(|k| field(k))
            .map(str::to_string),
    }?;
    // Comando de várias linhas: a primeira já diz o que é.
    Some(clip(detail.lines().next().unwrap_or_default()))
}

/// Papel na orquestração pela skill carregada; vale a última (a sessão pode trocar).
fn skill_role(skill: &str) -> Option<&'static str> {
    if skill.contains("orquestrador") {
        Some("orquestrador")
    } else if skill.contains("coordenador") {
        Some("coordenador")
    } else {
        None
    }
}

/// O que o histórico diz da sessão: a última atividade, o papel e as mensagens com outras sessões.
pub(crate) struct Scan {
    pub activity: Option<Activity>,
    pub role: Option<&'static str>,
    pub messages: Vec<PeerMsg>,
}

pub(crate) fn scan(jsonl: &str) -> Scan {
    let mut out = Scan { activity: None, role: None, messages: Vec::new() };
    for entry in jsonl.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
        // Subagentes gravam no mesmo arquivo em versões antigas: aparecem como filhos, não aqui.
        if entry.get("isSidechain").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let at = entry.get("timestamp").and_then(Value::as_str).map(str::to_string);
        let content = entry.pointer("/message/content");
        match entry.get("type").and_then(Value::as_str) {
            Some("user") => {
                let Some(text) = content.and_then(Value::as_str) else { continue };
                if let Some(peer) = peer_message(text) {
                    out.messages.push(PeerMsg { out: false, summary: first_line(&peer.body), peer: peer.from, peer_name: peer.name, at });
                } else if let Some(role) = text.contains("<command-name>").then(|| skill_role(text)).flatten() {
                    out.role = Some(role);
                }
            }
            Some("assistant") => {
                for part in content.and_then(Value::as_array).into_iter().flatten() {
                    match part.get("type").and_then(Value::as_str) {
                        Some("text") => {
                            if let Some(text) = part.get("text").and_then(Value::as_str).filter(|t| !t.trim().is_empty()) {
                                out.activity = Some(Activity::Text { text: clip(text) });
                            }
                        }
                        Some("tool_use") => {
                            let name = part.get("name").and_then(Value::as_str).unwrap_or("ferramenta").to_string();
                            let input = part.get("input").unwrap_or(&Value::Null);
                            let field = |k: &str| input.get(k).and_then(Value::as_str);
                            if name == "Skill" {
                                if let Some(role) = field("skill").and_then(skill_role) {
                                    out.role = Some(role);
                                }
                            }
                            // Mensagem pra subagente ("a" + 16 hex) não é entre sessões.
                            if let Some(to) = (name == "SendMessage").then(|| field("to")).flatten().filter(|to| to.starts_with("uds:") || !is_agent_id(to)) {
                                let summary = field("summary").filter(|s| !s.trim().is_empty()).map_or_else(|| first_line(field("message").unwrap_or("")), first_line);
                                out.messages.push(PeerMsg { out: true, peer: to.to_string(), peer_name: None, summary, at: at.clone() });
                            }
                            let detail = tool_detail(&name, input);
                            out.activity = Some(Activity::Tool { name, detail });
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    let skip = out.messages.len().saturating_sub(MAX_MESSAGES);
    out.messages.drain(..skip);
    out
}

fn is_agent_id(to: &str) -> bool {
    to.len() == 17 && to.starts_with('a') && to[1..].chars().all(|c| c.is_ascii_hexdigit())
}

/// O que veio por último no histórico: uma fala ou uma ferramenta.
#[cfg(test)]
fn last_activity(jsonl: &str) -> Option<Activity> {
    scan(jsonl).activity
}

/// Nome da sessão de um pid, pelo sessions/<pid>.json da mesma conta.
fn session_name(config: &std::path::Path, pid: u32) -> Option<String> {
    let info: Value = serde_json::from_str(&std::fs::read_to_string(config.join(format!("sessions/{pid}.json"))).ok()?).ok()?;
    info.get("name")?.as_str().map(str::to_string)
}

fn peek(pid: u32) -> Option<Peek> {
    let proc = suggest::read_proc(pid)?;
    let config = suggest::config_dir(&proc.env);
    let info = suggest::session_info(pid, &proc).map(|(_, info, _)| info);
    let text = |k: &str| info.as_ref().and_then(|i| i.get(k)).and_then(Value::as_str).map(str::to_string);
    let scan = suggest::transcript(pid, &proc).and_then(|p| suggest::read_tail(&p)).map(|t| scan(&t));
    let (activity, role, mut messages) = scan.map_or((None, None, Vec::new()), |s| (s.activity, s.role, s.messages));
    // Quem recebe pelo socket não sabe o nome: procura na mesma conta.
    if let Some(config) = &config {
        for m in messages.iter_mut().filter(|m| m.peer_name.is_none()) {
            m.peer_name = socket_pid(&m.peer).and_then(|p| session_name(config, p));
        }
    }
    Some(Peek {
        pid,
        name: text("name"),
        socket: text("messagingSocketPath").map(|s| if s.starts_with("uds:") { s } else { format!("uds:{s}") }),
        config_dir: config.map(|p| p.to_string_lossy().into_owned()),
        role,
        activity,
        messages,
    })
}

/// O que o Claude da aba está fazendo (None sem Claude na aba).
#[tauri::command]
pub async fn claude_peek(state: State<'_, PtyState>, id: u32) -> Result<Option<Peek>, String> {
    let Some(fg) = crate::pty::foreground_pid(&state, id) else { return Ok(None) };
    tauri::async_runtime::spawn_blocking(move || peek(fg)).await.map_err(|e| e.to_string())
}

fn session_steps(pid: u32) -> Vec<crate::agents::Step> {
    let Some(proc) = suggest::read_proc(pid) else { return Vec::new() };
    let Some(tail) = suggest::transcript(pid, &proc).and_then(|p| suggest::read_tail(&p)) else { return Vec::new() };
    let mut steps = crate::agents::steps(&tail);
    // "sessão 78690" vira o nome dela, quando a sessão ainda está aberta.
    if let Some(config) = suggest::config_dir(&proc.env) {
        for step in &mut steps {
            if let crate::agents::Step::Tool { summary, .. } | crate::agents::Step::Message { from: summary, .. } = step {
                if let Some(rest) = summary.strip_prefix("→ sessão ").or_else(|| summary.strip_prefix("sessão ")) {
                    let pid: String = rest.chars().take_while(char::is_ascii_digit).collect();
                    if let Some(name) = pid.parse().ok().and_then(|p| session_name(&config, p)) {
                        *summary = summary.replacen(&format!("sessão {pid}"), &name, 1);
                    }
                }
            }
        }
    }
    steps
}

/// A conversa da sessão do Claude da aba (pedidos, respostas, ferramentas e mensagens de outras sessões).
#[tauri::command]
pub async fn claude_session_steps(state: State<'_, PtyState>, id: u32) -> Result<Vec<crate::agents::Step>, String> {
    let Some(fg) = crate::pty::foreground_pid(&state, id) else { return Ok(Vec::new()) };
    tauri::async_runtime::spawn_blocking(move || session_steps(fg)).await.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ferramenta_depois_da_fala() {
        let jsonl = concat!(
            r#"{"type":"user","message":{"content":"roda os testes"}}"#,
            "\n",
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Vou rodar."}]}}"#,
            "\n",
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Bash","input":{"command":"npm test\nnpm run build"}}]}}"#,
        );
        assert_eq!(last_activity(jsonl), Some(Activity::Tool { name: "Bash".into(), detail: Some("npm test".into()) }));
    }

    #[test]
    fn fala_depois_da_ferramenta() {
        let jsonl = concat!(
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Read","input":{"file_path":"/x/a.rs"}}]}}"#,
            "\n",
            r#"{"type":"user","message":{"content":[{"type":"tool_result","content":"..."}]}}"#,
            "\n",
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Posso rodar o migrate?"}]}}"#,
        );
        assert_eq!(last_activity(jsonl), Some(Activity::Text { text: "Posso rodar o migrate?".into() }));
    }

    #[test]
    fn mensagem_pra_outra_sessao() {
        let jsonl = r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"SendMessage","input":{"to":"webhooks","summary":"Tirar excluir conta do escopo","message":"..."}}]}}"#;
        assert_eq!(
            last_activity(jsonl),
            Some(Activity::Tool { name: "SendMessage".into(), detail: Some("→ webhooks: Tirar excluir conta do escopo".into()) })
        );
    }

    #[test]
    fn ignora_subagente_e_linha_cortada() {
        let jsonl = concat!(
            r#"ype":"assistant","message":{"#,
            "\n",
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Pronto."}]}}"#,
            "\n",
            r#"{"type":"assistant","isSidechain":true,"message":{"content":[{"type":"text","text":"do subagente"}]}}"#,
        );
        assert_eq!(last_activity(jsonl), Some(Activity::Text { text: "Pronto.".into() }));
    }

    #[test]
    fn corta_texto_longo() {
        let text = "á".repeat(MAX_TEXT + 10);
        assert_eq!(clip(&text).chars().count(), MAX_TEXT + 1);
    }

    // Formato real do histórico (anonimizado): quem recebe vê o socket e o nome de quem mandou.
    const RECEBIDA: &str = r#"{"type":"user","isMeta":true,"timestamp":"2026-12-10T14:50:00Z","message":{"role":"user","content":"Another Claude session sent a message:\n<cross-session-message from=\"uds:/run/user/1000/cc-socks/78690.sock\" from-name=\"orquestrador-x-b7\" from-mode=\"prompting\">\nPedido de status da frente.\nResponda em 6 linhas.\n</cross-session-message>\n\nThis came from another Claude session."}}"#;
    const ENVIADA: &str = r#"{"type":"assistant","timestamp":"2026-12-10T14:51:00Z","message":{"content":[{"type":"tool_use","id":"t1","name":"SendMessage","input":{"to":"uds:/run/user/1000/cc-socks/78690.sock","summary":"PR 1: commit feito","message":"Commit abc123 feito.\nGates verdes.","type":"message","recipient_kind":"session"}}]}}"#;
    const PRO_SUBAGENTE: &str = r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t2","name":"SendMessage","input":{"to":"a0e8a7d652bc5928a","message":"continua"}}]}}"#;
    const SKILL: &str = r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t3","name":"Skill","input":{"skill":"gopay-dev:coordenador"}}]}}"#;

    #[test]
    fn mensagem_recebida_de_outra_sessao() {
        let text: Value = serde_json::from_str(RECEBIDA).unwrap();
        let peer = peer_message(text.pointer("/message/content").unwrap().as_str().unwrap()).unwrap();
        assert_eq!(peer.from, "uds:/run/user/1000/cc-socks/78690.sock");
        assert_eq!(peer.name.as_deref(), Some("orquestrador-x-b7"));
        assert_eq!(peer.body, "Pedido de status da frente.\nResponda em 6 linhas.");
        assert_eq!(socket_pid(&peer.from), Some(78690));
    }

    #[test]
    fn papel_e_mensagens_entre_sessoes() {
        let jsonl = [SKILL, RECEBIDA, ENVIADA, PRO_SUBAGENTE].join("\n");
        let s = scan(&jsonl);
        assert_eq!(s.role, Some("coordenador"));
        assert_eq!(
            s.messages,
            vec![
                PeerMsg {
                    out: false,
                    peer: "uds:/run/user/1000/cc-socks/78690.sock".into(),
                    peer_name: Some("orquestrador-x-b7".into()),
                    summary: "Pedido de status da frente.".into(),
                    at: Some("2026-12-10T14:50:00Z".into()),
                },
                PeerMsg {
                    out: true,
                    peer: "uds:/run/user/1000/cc-socks/78690.sock".into(),
                    peer_name: None,
                    summary: "PR 1: commit feito".into(),
                    at: Some("2026-12-10T14:51:00Z".into()),
                },
            ]
        );
    }

    #[test]
    fn papel_pelo_comando_digitado() {
        let jsonl = r#"{"type":"user","message":{"content":"<command-name>/gopay-dev:orquestrador</command-name>\n<command-args>shopify</command-args>"}}"#;
        assert_eq!(scan(jsonl).role, Some("orquestrador"));
    }

    #[test]
    fn conversa_mostra_mensagem_e_envio() {
        let steps = crate::agents::steps(&[RECEBIDA, ENVIADA].join("\n"));
        assert!(matches!(&steps[0], crate::agents::Step::Message { from, text } if from == "orquestrador-x-b7" && text.starts_with("Pedido de status")));
        assert!(matches!(&steps[1], crate::agents::Step::Tool { summary, detail: Some(d), .. } if summary == "→ sessão 78690: PR 1: commit feito" && d.starts_with("Commit abc123")));
    }

}
