<script setup lang="ts">
import { computed } from "vue";
import { STATE_LABEL, type Activity, type CardState, type Role } from "../lib/overview";

/** Card de uma aba na visão geral. Altura fixa: o que cresce (agentes, mensagens) vira contador. */
const props = defineProps<{
  name: string;
  state: CardState;
  since: string;
  activity: Activity | null;
  account: string | null;
  role: Role | null;
  running: number;
  color: string | null;
}>();
defineEmits<{ open: [] }>();

const line = computed(() => {
  const a = props.activity;
  if (!a) return "";
  return a.kind === "text" ? (a.text.split("\n").find((l) => l.trim()) ?? "") : `${a.name}${a.detail ? ` · ${a.detail}` : ""}`;
});
</script>

<template>
  <button class="card" :class="state" :style="color ? { '--tab': color } : {}" @click="$emit('open')">
    <span class="top">
      <span class="name" :title="name">{{ name }}</span>
      <span v-if="role" class="badge role">{{ role }}</span>
      <span v-if="account" class="badge">{{ account }}</span>
    </span>
    <span class="state">
      <span class="dot" />{{ STATE_LABEL[state] }}{{ since }}
      <span v-if="running" class="agents" :title="`${running} ${running === 1 ? 'subagente rodando' : 'subagentes rodando'}`">
        <span class="dot" />{{ running }} {{ running === 1 ? "agente" : "agentes" }}
      </span>
    </span>
    <span class="activity" :title="line">{{ line || " " }}</span>
  </button>
</template>

<style scoped>
.card {
  --tone: var(--fg-muted);
  display: flex;
  flex-direction: column;
  gap: 4px;
  width: 100%;
  min-width: 0;
  padding: 8px 11px;
  border: 1px solid var(--border);
  border-top: 2px solid var(--tab, var(--border));
  border-radius: 7px;
  background: var(--bg-elevated);
  color: var(--fg);
  font: inherit;
  text-align: left;
  cursor: pointer;
}
.card:hover,
.card:focus-visible {
  border-color: var(--tone);
  outline: none;
}
.card.working {
  --tone: var(--claude);
}
.card.waiting {
  --tone: var(--yellow);
  animation: pulse 1.6s ease-in-out infinite;
}
.card.done {
  --tone: var(--green);
}
@keyframes pulse {
  50% {
    box-shadow: 0 0 0 3px color-mix(in srgb, var(--yellow) 30%, transparent);
  }
}
.top {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
}
.name {
  min-width: 0;
  overflow: hidden;
  font-weight: 600;
  white-space: nowrap;
  text-overflow: ellipsis;
}
.badge {
  flex-shrink: 0;
  padding: 0 6px;
  border: 1px solid var(--border);
  border-radius: 9px;
  color: var(--fg-muted);
  font-size: 11px;
}
.badge.role {
  border-color: color-mix(in srgb, var(--purple) 50%, transparent);
  color: var(--purple);
}
.state {
  display: flex;
  align-items: center;
  gap: 6px;
  color: var(--tone);
  font-size: 12px;
  white-space: nowrap;
}
.dot {
  flex: none;
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: currentColor;
}
.working > .state > .dot,
.agents .dot {
  animation: blink 1s ease-in-out infinite;
}
@keyframes blink {
  50% {
    opacity: 0.3;
  }
}
.agents {
  display: flex;
  align-items: center;
  gap: 5px;
  margin-left: auto;
  color: var(--claude);
}
.activity {
  overflow: hidden;
  color: var(--fg-muted);
  font-size: 12px;
  white-space: nowrap;
  text-overflow: ellipsis;
}
</style>
