import type { TalkerAlias } from '../api/talkers';

let aliases = $state<TalkerAlias[]>([]);

// Derived lookup: (system_id, src_id) -> alias string
let aliasMap = $derived.by(() => {
  const map: Record<string, TalkerAlias> = {};
  for (const a of aliases) {
    map[`${a.system_id}:${a.src_id}`] = a;
  }
  return map;
});

export function getTalkerState() {
  return {
    get aliases() { return aliases; },
    set aliases(v: TalkerAlias[]) { aliases = v; },
    get aliasMap() { return aliasMap; },
  };
}

export function lookupAlias(systemId: number, srcId: number): TalkerAlias | undefined {
  return aliasMap[`${systemId}:${srcId}`];
}

export function getAliasName(systemId: number, srcId: number): string | undefined {
  return aliasMap[`${systemId}:${srcId}`]?.alias;
}
