// The only thing that talks to the server. Shapes mirror crates/core.

export interface Entry {
  id: string;
  project: string | null;
  title: string;
  summary: string;
  pinned?: boolean;
  updated_at: string;
}
export interface Memory extends Entry {
  revision: string;
  body: string;
  keywords?: string;
  updated_by: string;
  created_at: string;
}
export interface Hit extends Entry {
  snippet: string;
}
export interface Revision {
  revision: string;
  project: string | null;
  title: string;
  summary: string;
  body: string;
  keywords: string;
  pinned: boolean;
  deleted: boolean;
  written_by: string;
  created_at: string;
}
export interface Listing {
  memories: Entry[];
  total: number;
  all: number;
  general: number;
  deleted: number;
  projects: { name: string; count: number }[];
}
export interface Client {
  id: string;
  name: string;
  scopes: string[];
  created_at: string;
  last_used_at: string | null;
  revoked_at: string | null;
}

/** An AI app that Portable can set up by itself. */
export interface App {
  app: string;
  name: string;
  found: boolean;
  client_id: string | null;
}
export interface Connected {
  name: string;
  next: string;
  /** Whether its instructions now mention Portable. */
  instructed: boolean;
}

/** An AI that Portable itself could use. */
export interface Provider {
  id: string;
  name: string;
  kind: "app" | "local" | "service";
  found: boolean;
  address?: string;
}
export interface Choice {
  provider: string;
  model?: string | null;
  address?: string | null;
  key?: string;
}
export interface Providers {
  providers: Provider[];
  /** Installed, but Portable can't use them. */
  unsupported: { name: string; why: string }[];
  /** The ones it may use, first choice first. */
  chosen: (Choice & { name: string; has_key: boolean })[];
  balance: boolean;
}
/** What an app says about the user's account with it. */
export interface Account {
  signed_in: boolean | null;
  plan: string | null;
  limits: { name: string; used: number; resets: string | number | null }[];
  left: number | null;
}
export interface Dreaming {
  automatic: boolean;
  running: boolean;
  changed: number;
  answered: number;
  questions: number;
}
export interface DreamItem {
  number: number;
  kind: "merge" | "rewrite" | "remove" | "keywords" | "question";
  text: string;
  undone: boolean;
  open: boolean;
  answer: string | null;
  memories: { id: string; title: string; deleted: boolean }[];
}
export interface Dream {
  id: string;
  at: string;
  thinker: string;
  error: string | null;
  items: DreamItem[];
}

export class ApiError extends Error {
  constructor(
    public code: string,
    message: string,
    public current?: Memory,
  ) {
    super(message);
  }
}

const KEY = "session";

class Session {
  token = $state(localStorage.getItem(KEY));
  offline = $state(false);

  set(token: string | null) {
    this.token = token;
    if (token) localStorage.setItem(KEY, token);
    else localStorage.removeItem(KEY);
  }
}
export const session = new Session();

async function send<T>(method: string, path: string, token: string, body?: unknown): Promise<T> {
  let response: Response;
  try {
    response = await fetch(`/api/v1/${path}`, {
      method,
      headers: { "Content-Type": "application/json", Authorization: `Bearer ${token}` },
      body: JSON.stringify(body),
    });
  } catch {
    session.offline = true;
    throw new ApiError("offline", "Portable isn't running.");
  }
  session.offline = false;
  // Only end the session that was refused, not one that has since replaced it.
  if (response.status === 401 && session.token === token) session.set(null);
  const data = await response.json().catch(() => null);
  if (!response.ok) {
    const e = data?.error;
    throw new ApiError(e?.code ?? "internal", e?.message ?? "Something went wrong.", e?.current);
  }
  return data as T;
}

const call = <T>(operation: string, input: unknown = {}) =>
  send<T>("POST", operation, session.token ?? "", input);

export async function signIn(code: string) {
  session.set((await send<{ token: string }>("POST", "session", code, {})).token);
}

export interface Fields {
  title: string;
  summary: string;
  body: string;
  keywords: string;
  /** Empty means it applies everywhere. */
  project: string;
}

export type ListInput = { filter?: "all" | "general" | "deleted"; project?: string };

export const api = {
  list: (input: ListInput, limit: number) => call<Listing>("memory/list", { ...input, limit }),
  search: (query: string) =>
    call<{ results: Hit[] }>("memory/search", { query, limit: 50 }).then((r) => r.results),
  read: (id: string) => call<Memory>("memory/read", { id }),
  create: (fields: Fields) => call<Memory>("memory/create", fields),
  update: (id: string, base_revision: string, fields: Fields) =>
    call<Memory>("memory/update", { id, base_revision, ...fields }),
  pin: (id: string, base_revision: string, pinned: boolean) =>
    call<Memory>("memory/update", { id, base_revision, pinned }),
  remove: (id: string, base_revision: string) => call("memory/delete", { id, base_revision }),
  history: (id: string) =>
    call<{ revisions: Revision[] }>("memory/history", { id }).then((r) => r.revisions),
  restore: (id: string, revision: string) => call<Memory>("memory/restore", { id, revision }),
  erase: (id: string) => call("memory/erase", { id }),
  /** Where Portable is installed. */
  program: () =>
    send<{ program: string }>("GET", "status", session.token ?? "").then((r) => r.program),
  clients: () => call<{ clients: Client[] }>("client/list").then((r) => r.clients),
  addClient: (name: string, read_only: boolean) =>
    call<{ id: string; name: string; token: string }>("client/create", { name, read_only }),
  apps: () => call<{ apps: App[] }>("app/list").then((r) => r.apps),
  connect: (app: string) => call<Connected>("app/connect", { app }),
  disconnect: (app: string) => call("app/disconnect", { app }),
  providers: () => call<Providers>("ai/list"),
  models: (choice: Choice) => call<{ models: string[] }>("ai/models", choice).then((r) => r.models),
  accounts: () => call<{ accounts: Record<string, Account>; reserve: number }>("ai/accounts"),
  addAi: (choice: Choice) => call("ai/add", choice),
  removeAi: (provider: string) => call("ai/remove", { provider }),
  arrangeAi: (order: string[], balance: boolean) => call("ai/arrange", { order, balance }),
  dreaming: () => call<Dreaming>("dreaming/status"),
  automatic: (automatic: boolean) => call<Dreaming>("dreaming/configure", { automatic }),
  dream: () => call<Dreaming>("dreaming/start"),
  dreams: () => call<{ dreams: Dream[] }>("dream/list").then((r) => r.dreams),
  undoDream: (item: number) => call("dream/undo", { item }),
  answerDream: (item: number, answer: string) => call("dream/answer", { item, answer }),
  revokeClient: (id: string) => call("client/revoke", { id }),
};

export const message = (e: unknown) => (e instanceof Error ? e.message : "Something went wrong.");
