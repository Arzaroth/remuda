export type Provider = { id: string; name: string; warm?: boolean; signsOut?: boolean };

export type Credential = {
  id: string;
  provider: string;
  name: string;
  label: string | null;
  email: string;
  accountId?: string | null;
  plan: string | null;
  active: boolean;
  running?: boolean;
  expiresAt: number | null;
  refreshTokenExpiresAt: number | null;
  needsSignIn?: boolean;
  verified: boolean;
  region?: string | null;
};

export type Live = {
  id: string;
  provider: string;
  state: 'signed_out' | 'foreign' | 'unreadable' | 'stored' | 'unstored';
  what?: string;
  error?: string;
  name?: string;
  confirmed?: boolean;
  email?: string | null;
};

export type Window = {
  title: string;
  minutes?: number | null;
  usedPercent: number;
  resetsAt: string | null;
  plannedResets?: number[];
  trail?: [number, number][] | null;
  past?: { openedAt: number; samples: [number, number][] }[];
  extra?: boolean;
};

export type Usage = {
  stale?: boolean;
  staleReason?: string | null;
  askedAt?: string | null;
  error?: string | null;
  credentialState?: string | null;
  planWeight?: number | null;
  plan?: string | null;
  windows: Window[];
  bankedResets?: Banked | null;
  accounts?: Record<string, Usage>;
};

export type ResetKind = 'session' | 'weekly' | 'full' | 'fable';
export type Banked = {
  available: number;
  expiresAt: string | null;
  kinds?: { kind: ResetKind; count: number; expiresAt: string | null; clears?: string[]; idle?: boolean }[];
};

export type Shown = Usage & { passive?: boolean; missing?: boolean; behind?: boolean };

export type Level = 'ok' | 'info' | 'warn' | 'bad';

export type Vital = {
  id: string;
  level: Level;
  title: string;
  detail: string;
  since?: number;
  fix?: string;
  items?: string[];
};

export type Health = {
  vitals: Vital[];
  tokengauge: boolean;
  switchedAt: Record<string, number>;
};

type Part = { name: string; active: boolean; window: Window; weight: number };

// A window added up across a CLI's logins, as the server sends it.
export type Combined = {
  title: string;
  weighted: boolean;
  used: number;
  of: number;
  pooled: number;
  parts: Part[];
  widths: number[];
  leftOut: string[];
};

// While it runs, the same work moves the percent `rate` times as fast.
export type Offer = { from: number; until: number; rate: number };

export type ProviderShown = {
  usage: Shown | null;
  accounts: Record<string, Shown>;
  weighable: boolean;
  weighted: Combined[];
  absolute: Combined[];
  offers?: Offer[];
};

export type AutoSeen = {
  name: string;
  tier: number | null;
  score: number | null;
  usable: boolean;
  maxed: boolean;
  note: string;
};

export type AutoStatus = {
  enabled: boolean;
  at: number;
  decision: {
    rule: string | null;
    logins: AutoSeen[];
    action: { kind: 'stay' | 'switch' | 'hold'; to?: string; why: string };
  };
  switched?: { at: number; to: string; why: string };
  error?: string;
};

export type ProxyKey = { relogin?: boolean; id: string; name: string; key: string; scope?: { alias?: string; aliases?: string[]; fallback?: string; policy: string }; created: number };

export type ProxyRoute = { provider: string; models: string[]; formats: string[] };

export type Firewall = { name: string; open: boolean | null; commands: string[] };

export type Proxy = {
  enabled: boolean;
  port: number;
  lan: boolean;
  https?: boolean;
  certificate?: {
    registration: string;
    suggested: string | null;
    pendingLan: string | null;
    selfIssued: boolean;
    fingerprint: string | null;
    expires: number | null;
  } | null;
  publicUrl?: string | null;
  host: string | null;
  firewall: Firewall | null;
  running: number | null;
  error: string | null;
  baseUrls: { openai: string; claude: string };
  keys: ProxyKey[];
  routes: ProxyRoute[];
};

export type Door = { address: string; interface: string | null; error: string | null; firewall: Firewall | null };

export type Remote = {
  enabled: boolean;
  on: boolean;
  error: string | null;
  password: boolean;
  shortest: number;
  port: number;
  listen: string[];
  names: string[];
  urls: { url: string; front: boolean }[];
  addresses: { interface: string; address: string }[];
  doors: Door[];
  sessions: number;
  here: boolean;
  session: boolean;
};

export type WarmStatus =
  | { state: 'pinged'; at: number; model: string; lastPing?: number }
  | { state: 'failed'; at: number; error: string; lastPing?: number }
  | { state: 'open'; resetsAt: number; lastPing?: number }
  | { state: 'waiting'; why: string; lastPing?: number };

export type LogEvent = {
  at: number;
  kind: 'switch' | 'auto' | 'refresh' | 'warm' | 'reset' | 'proxy' | 'store' | 'run';
  provider?: string;
  name?: string;
  by?: 'cli' | 'page' | 'auto' | 'hook';
  ok: boolean;
  message: string;
};

export type Watched = {
  fingerprint?: string | null;
  registration: string;
  name: string;
  origin: string;
  updated: number;
  problem: string | null;
  logins: {
    provider: string;
    name: string;
    state: 'ok' | 'expiring' | 'unverified' | 'needsSignIn';
    canRelogin: boolean;
    refreshTokenExpiresAt: number | null;
  }[];
};

export type ResetPlan = { id: string; provider: string; login: string | null; minutes: number | null; at: number; created: number };

export type State = {
  watched?: Watched[];
  watchError?: string;
  plannedResets?: ResetPlan[];
  planError?: string;
  store: string;
  providers: Provider[];
  credentials: Credential[];
  live: Live[];
  health: Health;
  usage: { updatedAt: number | null; providers: Record<string, Usage> } | null;
  shown: Record<string, ProviderShown>;
  auto?: Record<string, AutoStatus | { enabled: false } | string>;
  warm?: Record<string, WarmStatus>;
  proxy: Proxy;
  remote: Remote;
};
