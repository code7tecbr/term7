<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, reactive, ref } from "vue";
import { claudeState } from "../lib/api";
import {
  accountLabel,
  claudePeek,
  elapsed,
  orchestrations,
  runningAgents,
  sections,
  stateSince,
  type CardState,
  type Peek,
} from "../lib/overview";
import { claudeAgents, type Agent } from "../lib/pty";
import type { Group, Tab } from "../state/tabs";
import OverviewCard from "./OverviewCard.vue";
import OverviewPopup from "./OverviewPopup.vue";

/**
 * Visão geral: as orquestrações em árvore no topo (quem conversa com quem, pelas mensagens
 * entre sessões) e as outras abas com Claude por grupo.
 */
const props = defineProps<{
  tabs: Tab[];
  groups: Group[];
  title: (tab: Tab) => string;
  ptyOf: (tab: Tab) => number | undefined;
  voice: "idle" | "recording" | "transcribing" | "speaking";
  voiceSecs: number;
}>();
const emit = defineEmits<{ close: []; go: [tabId: number]; send: [tabId: number, text: string]; voice: [] }>();

const root = ref<HTMLDivElement>();
const peeks = reactive(new Map<number, Peek | null>());
const agents = reactive(new Map<number, Agent[]>());
const selected = ref<number | null>(null);
const now = ref(Date.now());

const claudeTabs = computed(() => props.tabs.filter((t) => claudeState(t) !== null));
const others = computed(() => props.tabs.length - claudeTabs.value.length);
const tree = computed(() => orchestrations(props.tabs, peeks, now.value));
const groupView = computed(() => sections(tree.value.loose, props.groups).sections);
const selectedTab = computed(() => props.tabs.find((t) => t.id === selected.value) ?? null);
// Só vale mostrar a conta quando tem Claude de mais de uma.
const manyAccounts = computed(() => new Set([...peeks.values()].map((p) => p?.config_dir ?? null)).size > 1);

const state = (tab: Tab) => claudeState(tab) as CardState;

function since(tab: Tab) {
  const at = stateSince(tab.id);
  return at === null ? "" : ` há ${elapsed(now.value - at)}`;
}

/** Props do card de uma aba. */
function card(tab: Tab) {
  const peek = peeks.get(tab.id) ?? null;
  return {
    name: props.title(tab),
    state: state(tab),
    since: since(tab),
    activity: peek?.activity ?? null,
    account: manyAccounts.value ? accountLabel(peek?.config_dir ?? null) : null,
    role: peek?.role ?? null,
    running: runningAgents(agents.get(tab.id) ?? []),
    color: tab.color,
  };
}

/** Mensagem que acabou de passar pela linha: ela pisca pra chamar o olho. */
const fresh = (at: number) => now.value - at < 20_000;

let busy = false;
async function poll() {
  if (busy) return;
  busy = true;
  try {
    await Promise.all(
      claudeTabs.value.map(async (tab) => {
        const pty = props.ptyOf(tab);
        if (pty === undefined) return;
        const [peek, list] = await Promise.all([claudePeek(pty).catch(() => null), claudeAgents(pty).catch(() => [])]);
        peeks.set(tab.id, peek);
        agents.set(tab.id, list);
      }),
    );
  } finally {
    busy = false;
  }
}

// Polling só enquanto a tela está aberta: fechada, nada roda.
const pollTimer = setInterval(poll, 2500);
const clock = setInterval(() => (now.value = Date.now()), 1000);

function onKey(e: KeyboardEvent) {
  if (e.key !== "Escape") return;
  e.preventDefault();
  e.stopPropagation();
  if (selected.value !== null) selected.value = null;
  else emit("close");
}

onMounted(() => {
  poll();
  window.addEventListener("keydown", onKey, true);
  root.value?.focus();
});
onBeforeUnmount(() => {
  clearInterval(pollTimer);
  clearInterval(clock);
  window.removeEventListener("keydown", onKey, true);
});
</script>

<template>
  <div ref="root" class="overview" tabindex="-1" role="dialog" aria-label="Visão geral das abas">
    <header @mousedown.prevent>
      <span class="title">Visão geral</span>
      <span class="muted">
        {{ claudeTabs.length }} com Claude<template v-if="others"> · +{{ others }} {{ others === 1 ? "terminal" : "terminais" }}</template>
      </span>
      <button class="close" title="Fechar (Esc ou Ctrl+Shift+O)" @click="emit('close')">
        <svg viewBox="0 0 16 16" width="13" height="13"><path d="M4 4l8 8M12 4l-8 8" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" /></svg>
      </button>
    </header>

    <div class="scroll">
      <p v-if="!claudeTabs.length" class="empty">Nenhuma aba com o Claude aberto agora.</p>

      <section v-for="b in tree.blocks" :key="b.root.id" class="orch">
        <h3>Orquestração · {{ b.children.length + 1 }} sessões</h3>
        <div class="root-row">
          <div class="slot">
            <OverviewCard v-bind="card(b.root)" @open="selected = b.root.id" />
          </div>
        </div>
        <div class="kids">
          <div v-for="c in b.children" :key="c.tab.id" class="kid">
            <div
              class="link"
              :class="{ fresh: c.link && fresh(c.link.at), none: !c.link }"
              :title="c.link ? `${c.link.down ? 'Orquestrador → sessão' : 'Sessão → orquestrador'}: ${c.link.summary}` : ''"
            >
              <template v-if="c.link">
                <span class="arrow">{{ c.link.down ? "↓" : "↑" }}</span>
                <span class="summary">{{ c.link.summary || "(sem resumo)" }}</span>
                <span class="ago">{{ elapsed(now - c.link.at) }}</span>
              </template>
            </div>
            <div class="slot">
              <OverviewCard v-bind="card(c.tab)" @open="selected = c.tab.id" />
            </div>
          </div>
        </div>
      </section>

      <section v-for="s in groupView" :key="s.group?.id ?? 'soltas'" :style="{ '--group': s.group?.color ?? 'var(--border)' }">
        <h3>{{ s.group?.name ?? "Sem grupo" }}</h3>
        <div class="cards">
          <OverviewCard v-for="tab in s.tabs" :key="tab.id" v-bind="card(tab)" @open="selected = tab.id" />
        </div>
      </section>
    </div>

    <OverviewPopup
      v-if="selectedTab"
      :key="selectedTab.id"
      :tab="selectedTab"
      :title="title(selectedTab)"
      :pty="ptyOf(selectedTab)"
      :peek="peeks.get(selectedTab.id) ?? null"
      :agents="agents.get(selectedTab.id) ?? []"
      :since="since(selectedTab)"
      :voice="voice"
      :voice-secs="voiceSecs"
      @close="selected = null"
      @go="emit('go', selectedTab.id)"
      @send="(text) => emit('send', selectedTab!.id, text)"
      @voice="emit('voice')"
    />
  </div>
</template>

<style scoped>
.overview {
  position: fixed;
  inset: 0;
  z-index: 150;
  display: flex;
  flex-direction: column;
  background: color-mix(in srgb, var(--bg) 96%, transparent);
  outline: none;
}
header {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 12px 20px;
  border-bottom: 1px solid var(--border);
}
.title {
  font-weight: 600;
}
.muted,
.empty {
  color: var(--fg-muted);
  font-size: 12px;
}
.close {
  margin-left: auto;
  display: grid;
  place-items: center;
  width: 26px;
  height: 26px;
  border: 0;
  border-radius: 6px;
  background: none;
  color: var(--fg-muted);
  cursor: pointer;
}
.close:hover {
  background: var(--hover);
  color: var(--fg);
}
.scroll {
  flex: 1;
  overflow: auto;
  padding: 16px 20px 32px;
}
.empty {
  margin-top: 40px;
  text-align: center;
}
section {
  margin-bottom: 18px;
  padding: 10px 14px 14px;
  border: 1px solid var(--border);
  border-left: 3px solid var(--group, var(--border));
  border-radius: 8px;
}
h3 {
  margin: 0 0 10px;
  font-size: 12px;
  font-weight: 600;
  color: var(--fg-muted);
}
.cards {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(230px, 1fr));
  gap: 12px;
}

/* Orquestração: o orquestrador em cima e as sessões embaixo, ligadas como num organograma. */
.orch {
  --line: color-mix(in srgb, var(--purple) 45%, var(--border));
  --group: var(--purple);
  overflow-x: auto;
}
.slot {
  width: 100%;
  max-width: 300px;
  min-width: 210px;
}
.root-row {
  position: relative;
  display: flex;
  justify-content: center;
  padding-bottom: 14px;
}
/* Haste que desce do orquestrador até a linha horizontal. */
.root-row::after {
  content: "";
  position: absolute;
  bottom: 0;
  left: 50%;
  height: 14px;
  border-left: 1px solid var(--line);
}
.kids {
  display: flex;
  justify-content: center;
}
.kid {
  position: relative;
  display: flex;
  flex: 1 1 0;
  flex-direction: column;
  align-items: center;
  min-width: 230px;
  max-width: 340px;
  padding: 0 8px;
}
/* Linha horizontal: cada filho desenha a sua metade, e as pontas ficam sem. */
.kid::before,
.kid::after {
  content: "";
  position: absolute;
  top: 0;
  width: 50%;
  border-top: 1px solid var(--line);
}
.kid::before {
  left: 0;
}
.kid::after {
  right: 0;
}
.kid:first-child::before,
.kid:last-child::after {
  border-top: 0;
}
.kid:only-child::before,
.kid:only-child::after {
  border-top: 0;
}
/* A haste até o card leva a última mensagem trocada. */
.link {
  position: relative;
  display: flex;
  align-items: center;
  gap: 6px;
  width: 100%;
  height: 34px;
  padding: 0 4px;
  color: var(--fg-muted);
  font-size: 11.5px;
}
.link::before {
  content: "";
  position: absolute;
  top: 0;
  bottom: 0;
  left: 50%;
  border-left: 1px solid var(--line);
  z-index: 0;
}
.link > * {
  position: relative;
  z-index: 1;
  background: var(--bg);
}
.link.none::before {
  border-left-style: dashed;
}
.arrow {
  flex-shrink: 0;
  color: var(--purple);
  font-weight: 600;
}
.summary {
  min-width: 0;
  overflow: hidden;
  white-space: nowrap;
  text-overflow: ellipsis;
}
.ago {
  flex-shrink: 0;
  margin-left: auto;
}
.link.fresh .summary,
.link.fresh .arrow {
  color: var(--fg);
  animation: flash 1.2s ease-in-out 3;
}
@keyframes flash {
  50% {
    color: var(--purple);
  }
}
</style>
