export type Group = { name: string; accounts: string[] };
type Policy = Group & { groups: string[]; useAuto: boolean; requireQuota: boolean };
export type Rules = {
  groups: Group[];
  policies: Policy[];
  projects: { kind: string; pattern: string; policy: string; exception: boolean }[];
  aliases: { name: string; models: string[]; policy: string; passthrough?: boolean }[];
  unmatched: 'deny' | 'unmanaged';
};

// Commit only complete, unambiguous names. A typed prefix may itself be
// the name of a different group or policy with existing grants.
export function rename(rules: Rules, kind: 'groups' | 'policies' | 'aliases', index: number, name: string) {
  const list = rules[kind];
  if (!/^[a-zA-Z0-9_-][a-zA-Z0-9_.-]*$/.test(name) || name.endsWith('.meta')) return false;
  if (list.some((item, i) => i !== index && item.name === name)) return false;
  const old = list[index].name;
  if (old && kind === 'groups') {
    for (const p of rules.policies) p.groups = p.groups.map((g) => (g === old ? name : g));
  }
  if (old && kind === 'policies') {
    for (const item of [...rules.projects, ...rules.aliases]) {
      if (item.policy === old) item.policy = name;
    }
  }
  list[index].name = name;
  return true;
}
