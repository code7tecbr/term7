import { invoke } from "@tauri-apps/api/core";
import type { Group, Tab } from "../state/tabs";
import { claudeState, type ApiClaudeState } from "./api";
import type { Agent, AgentStep } from "./pty";

/** O que o Claude da aba fez por último, lido do histórico (overview.rs). */
export type Activity = { kind: "text"; text: string } | { kind: "tool"; name: string; detail: string | null };
/** Mensagem trocada com outra sessão. `peer`: o socket ("uds:...") ou o nome dela. */
export interface PeerMsg {
  out: boolean;
  peer: string;
  peer_name: string | null;
  summary: string;
  at: string | null;
}
export type Role = "orquestrador" | "coordenador";
export interface Peek {
  pid: number;
  name: string | null;
  socket: string | null;
  config_dir: string | null;
  role: Role | null;
  activity: Activity | null;
  messages: PeerMsg[];
}
export const claudePeek = (id: number) => invoke<Peek | null>("claude_peek", { id });
/** A conversa da sessão: pedidos, respostas, ferramentas e mensagens de outras sessões. */
export const claudeSessionSteps = (id: number) => invoke<AgentStep[]>("claude_session_steps", { id });

export type CardState = Exclude<ApiClaudeState, null>;
export const STATE_LABEL: Record<CardState, string> = {
  working: "trabalhando",
  waiting: "esperando você",
  done: "pronto",
  idle: "ocioso",
};

export interface Section {
  group: Group | null;
  tabs: Tab[];
}

/** Abas com Claude, por grupo na ordem da barra lateral; as soltas vão no fim. */
export function sections(tabs: Tab[], groups: Group[]): { sections: Section[]; others: number } {
  const byGroup = new Map<number | null, Tab[]>();
  let others = 0;
  for (const tab of tabs) {
    if (claudeState(tab) === null) {
      others++;
      continue;
    }
    const key = groups.some((g) => g.id === tab.groupId) ? tab.groupId : null;
    if (!byGroup.has(key)) byGroup.set(key, []);
    byGroup.get(key)!.push(tab);
  }
  const list: Section[] = [];
  for (const [key, list_] of byGroup) if (key !== null) list.push({ group: groups.find((g) => g.id === key)!, tabs: list_ });
  const loose = byGroup.get(null);
  if (loose) list.push({ group: null, tabs: loose });
  return { sections: list, others };
}

/** "~/.claude-code7" -> "code7"; a pasta padrão (~/.claude) vira "padrão". */
export function accountLabel(configDir: string | null): string | null {
  if (!configDir) return null;
  const base = configDir.replace(/\/+$/, "").split("/").pop() ?? "";
  if (base === ".claude") return "padrão";
  return base.replace(/^\./, "").replace(/^claude[-_.]?/, "") || base;
}

/** Última mensagem entre o orquestrador e um coordenador; `down` = o orquestrador mandou. */
export interface Link {
  summary: string;
  down: boolean;
  at: number;
}
export interface Orchestration {
  root: Tab;
  children: { tab: Tab; link: Link | null }[];
}

/** Só conversa recente liga as sessões: a de ontem não diz quem está junto hoje. */
const LINK_MAX_AGE = 24 * 3600_000;

/**
 * Orquestrações: sessões que trocaram mensagens viram uma árvore (o orquestrador em cima,
 * as outras embaixo). As abas com Claude que não falaram com ninguém voltam em `loose`.
 */
export function orchestrations(tabs: Tab[], peeks: Map<number, Peek | null>, now = Date.now()): { blocks: Orchestration[]; loose: Tab[] } {
  const claude = tabs.filter((t) => claudeState(t) !== null);
  const byPid = new Map<number, number>();
  const byName = new Map<string, number>();
  for (const tab of claude) {
    const p = peeks.get(tab.id);
    if (!p) continue;
    byPid.set(p.pid, tab.id);
    if (p.name) byName.set(p.name, tab.id);
  }
  const resolve = (m: PeerMsg) => {
    const pid = /cc-socks\/(\d+)\.sock$/.exec(m.peer)?.[1];
    return (pid ? byPid.get(Number(pid)) : byName.get(m.peer)) ?? (m.peer_name ? byName.get(m.peer_name) : undefined);
  };

  // A mensagem mais recente de cada par de abas, com quem mandou.
  const edges = new Map<string, { from: number; to: number; summary: string; at: number }>();
  for (const tab of claude) {
    for (const m of peeks.get(tab.id)?.messages ?? []) {
      const at = Date.parse(m.at ?? "");
      const other = resolve(m);
      if (other === undefined || other === tab.id || !(now - at < LINK_MAX_AGE)) continue;
      const key = [tab.id, other].sort((a, b) => a - b).join("-");
      const [from, to] = m.out ? [tab.id, other] : [other, tab.id];
      if ((edges.get(key)?.at ?? -1) < at) edges.set(key, { from, to, summary: m.summary, at });
    }
  }

  // Componentes ligados pelas mensagens.
  const parent = new Map(claude.map((t) => [t.id, t.id]));
  const find = (id: number): number => (parent.get(id) === id ? id : find(parent.get(id)!));
  for (const e of edges.values()) parent.set(find(e.from), find(e.to));
  const comps = new Map<number, Tab[]>();
  for (const tab of claude) {
    const r = find(tab.id);
    if (!comps.has(r)) comps.set(r, []);
    comps.get(r)!.push(tab);
  }

  const neighbors = (id: number) => [...edges.values()].filter((e) => e.from === id || e.to === id).length;
  const blocks: Orchestration[] = [];
  const loose: Tab[] = [];
  for (const members of comps.values()) {
    if (members.length < 2) {
      loose.push(...members);
      continue;
    }
    // O orquestrador declarado; sem ele, quem fala com mais sessões.
    const root =
      members.find((t) => peeks.get(t.id)?.role === "orquestrador") ??
      members.reduce((best, t) => (neighbors(t.id) > neighbors(best.id) ? t : best));
    const children = members
      .filter((t) => t !== root)
      .map((tab) => {
        const e = edges.get([root.id, tab.id].sort((a, b) => a - b).join("-"));
        return { tab, link: e ? { summary: e.summary, down: e.from === root.id, at: e.at } : null };
      });
    blocks.push({ root, children });
  }
  return { blocks, loose };
}

/** Subagentes rodando, pro contador do card. */
export const runningAgents = (agents: Agent[]) => agents.filter((a) => a.status === "running").length;

/** Pedido pra sessão repassar a resposta a um subagente dela (o Claude Code não aceita texto direto nele). */
export function relayToAgent(agent: Pick<Agent, "id" | "description" | "kind">, text: string): string {
  return `Pro subagente "${agent.description || agent.kind}" (id ${agent.id}), repasse pelo SendMessage, sem mudar nada: ${text}`;
}

/** Lista do popup: rodando primeiro, depois os mais recentes. */
export function sortAgents(agents: Agent[]): Agent[] {
  const time = (a: Agent) => Date.parse(a.updated ?? a.started ?? "") || 0;
  return [...agents].sort((a, b) => Number(b.status === "running") - Number(a.status === "running") || time(b) - time(a));
}

/** "45s", "3min", "1h 2min". */
export function elapsed(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000));
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  return m < 60 ? `${m}min` : `${Math.floor(m / 60)}h ${m % 60}min`;
}

/** Desde quando cada aba está no estado atual (o "trabalhando há 3min" do card). */
const since = new Map<number, { state: CardState; at: number }>();

export function noteState(tabId: number, state: ApiClaudeState, now = Date.now()) {
  if (state === null) return void since.delete(tabId);
  if (since.get(tabId)?.state !== state) since.set(tabId, { state, at: now });
}

export const stateSince = (tabId: number) => since.get(tabId)?.at ?? null;
