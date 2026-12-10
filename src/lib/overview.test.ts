import { describe, expect, it } from "vitest";
import type { Group, Tab } from "../state/tabs";
import { accountLabel, elapsed, noteState, orchestrations, relayToAgent, runningAgents, sections, sortAgents, stateSince, type Peek, type PeerMsg } from "./overview";
import type { Agent } from "./pty";

const tab = (id: number, fields: Partial<Tab> = {}) => ({ id, process: "claude", claude: null, groupId: null, ...fields }) as Tab;
const group = (id: number) => ({ id, name: `g${id}` }) as Group;
const agent = (id: string, status: Agent["status"], updated: string) => ({ id, status, started: updated, updated }) as Agent;

describe("sections", () => {
  it("agrupa só as abas com Claude, na ordem dos grupos, e soltas no fim", () => {
    const tabs = [tab(1), tab(2, { groupId: 7 }), tab(3, { process: "zsh" }), tab(4, { groupId: 7 }), tab(5, { groupId: 8 })];
    const { sections: list, others } = sections(tabs, [group(7), group(8)]);
    expect(list.map((s) => [s.group?.id ?? null, s.tabs.map((t) => t.id)])).toEqual([
      [7, [2, 4]],
      [8, [5]],
      [null, [1]],
    ]);
    expect(others).toBe(1);
  });

  it("grupo que não existe mais conta como aba solta", () => {
    expect(sections([tab(1, { groupId: 99 })], []).sections).toEqual([{ group: null, tabs: [tab(1, { groupId: 99 })] }]);
  });
});

describe("accountLabel", () => {
  it("dá nome curto à pasta de config", () => {
    expect(accountLabel("/home/x/.claude")).toBe("padrão");
    expect(accountLabel("/home/x/.claude-code7/")).toBe("code7");
    expect(accountLabel("/opt/trabalho")).toBe("trabalho");
    expect(accountLabel(null)).toBeNull();
  });
});

describe("agentes", () => {
  const list = [
    agent("velho", "done", "2026-11-18T11:00:00Z"),
    agent("recente", "done", "2026-11-18T11:58:00Z"),
    agent("rodando", "running", "2026-11-18T10:00:00Z"),
    agent("parado", "stalled", "2026-11-18T11:59:00Z"),
  ];

  it("o card conta só os que estão rodando", () => {
    expect(runningAgents(list)).toBe(1);
  });

  it("resposta pra um subagente vai pela sessão dona dele", () => {
    expect(relayToAgent({ id: "a1", description: "Implementa o PR 1", kind: "dev" }, "pode commitar")).toBe(
      'Pro subagente "Implementa o PR 1" (id a1), repasse pelo SendMessage, sem mudar nada: pode commitar',
    );
  });

  it("no popup, rodando primeiro e depois os mais recentes", () => {
    expect(sortAgents(list).map((a) => a.id)).toEqual(["rodando", "parado", "recente", "velho"]);
  });
});

describe("tempo no estado", () => {
  it("só reinicia quando o estado muda", () => {
    noteState(1, "working", 1000);
    noteState(1, "working", 5000);
    expect(stateSince(1)).toBe(1000);
    noteState(1, "done", 9000);
    expect(stateSince(1)).toBe(9000);
    noteState(1, null);
    expect(stateSince(1)).toBeNull();
  });

  it("formata a duração", () => {
    expect(elapsed(45_000)).toBe("45s");
    expect(elapsed(3 * 60_000)).toBe("3min");
    expect(elapsed(62 * 60_000)).toBe("1h 2min");
  });
});

describe("orchestrations", () => {
  const now = Date.parse("2026-12-10T15:00:00Z");
  const sock = (pid: number) => `uds:/run/user/1000/cc-socks/${pid}.sock`;
  const msg = (out: boolean, peer: string, summary: string, at = "2026-12-10T14:50:00Z"): PeerMsg => ({ out, peer, peer_name: null, summary, at });
  const peek = (pid: number, fields: Partial<Peek> = {}): Peek => ({
    pid,
    name: null,
    socket: sock(pid),
    config_dir: null,
    role: null,
    activity: null,
    messages: [],
    ...fields,
  });

  it("monta a árvore pelo orquestrador declarado e liga pelo socket ou pelo nome", () => {
    const tabs = [tab(1), tab(2), tab(3), tab(4)];
    const peeks = new Map<number, Peek | null>([
      [1, peek(100, { name: "f1", messages: [msg(true, "orq-b7", "PR 1: commit feito", "2026-12-10T14:55:00Z")] })],
      [2, peek(200, { name: "orq-b7", role: "orquestrador", messages: [msg(true, sock(100), "Passar trabalho", "2026-12-10T14:40:00Z"), msg(true, sock(300), "Status?")] })],
      [3, peek(300)],
      [4, peek(400)],
    ]);
    const { blocks, loose } = orchestrations(tabs, peeks, now);
    expect(blocks).toHaveLength(1);
    expect(blocks[0].root.id).toBe(2);
    expect(blocks[0].children.map((c) => [c.tab.id, c.link?.summary, c.link?.down])).toEqual([
      [1, "PR 1: commit feito", false],
      [3, "Status?", true],
    ]);
    expect(loose.map((t) => t.id)).toEqual([4]);
  });

  it("sem orquestrador declarado, a raiz é quem fala com mais sessões", () => {
    const tabs = [tab(1), tab(2), tab(3)];
    const peeks = new Map<number, Peek | null>([
      [1, peek(100)],
      [2, peek(200, { messages: [msg(true, sock(100), "a"), msg(true, sock(300), "b")] })],
      [3, peek(300)],
    ]);
    expect(orchestrations(tabs, peeks, now).blocks[0].root.id).toBe(2);
  });

  it("conversa velha ou com sessão que não está aberta não liga nada", () => {
    const tabs = [tab(1), tab(2)];
    const peeks = new Map<number, Peek | null>([
      [1, peek(100, { messages: [msg(true, sock(200), "ontem", "2026-12-08T10:00:00Z"), msg(true, sock(999), "fechada")] })],
      [2, peek(200)],
    ]);
    const { blocks, loose } = orchestrations(tabs, peeks, now);
    expect(blocks).toEqual([]);
    expect(loose.map((t) => t.id)).toEqual([1, 2]);
  });
});
