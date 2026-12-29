// The only thing that talks to the server. Shapes mirror crates/portable.

export interface Entry {
  id: string;
  project: string | null;
  title: string;
  summary: string;
  pinned?: boolean;
  updated_at: string;
  updated_by: string;
}
export interface Memory extends Entry {
  revision: string;
  body: string;
  keywords?: string;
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
/** An AI app that may use Portable. */
export interface App {
  id: string;
  name: string;
  read_only: boolean;
  last_used_at: string | null;
  /** Set if Portable looks after its settings. */
  kind: string | null;
}
/** One on this computer that Portable could connect by itself. */
export interface Found {
  kind: string;
  name: string;
}
export interface Connected {
  name: string;
  next: string;
  /** Whether its instructions now mention Portable. */
  instructed: boolean;
}

export interface Tool {
  name: string;
  title: string | null;
  description: string | null;
  read_only: boolean;
  on: boolean;
}
/** An MCP server whose tools Portable passes on. */
export interface ToolServer {
  id: string;
  name: string;
  /** Its program or site, without anything private. */
  runs: string;
  on: boolean;
  error: string | null;
  signed_out: boolean;
  /** Changes when its picture does. Nothing if it has none. */
  icon?: string | null;
  /** Where to, if it was just added and needs that. */
  sign_in_url?: string;
  tools: Tool[];
}
/** One that Portable knows about, which anyone can add. */
export interface KnownServer {
  name: string;
  about: string;
  url: string;
  access: "sign-in" | "key" | "open" | "own-app";
  key_page: string | null;
  /** Whose app it takes, and whether the user has made that. */
  app: string | null;
  app_made: boolean;
  added: boolean;
}
/** One time that an app used a tool. */
export interface ToolUse {
  id: string;
  app: string;
  server: string;
  tool: string;
  error: string | null;
  /** Nothing while it is still going. */
  finished_at: string | null;
  created_at: string;
}
/** One that another app is set up to use. */
export interface FoundServer {
  app: string;
  app_name: string;
  name: string;
  runs: string | null;
  /** Why Portable can't copy it, if it can't. */
  problem: string | null;
}

/** An AI that Portable itself could use. */
export interface Ai {
  id: string;
  name: string;
  kind: "app" | "local" | "service";
  found: boolean;
  address?: string;
}
export interface Choice {
  id: string;
  model?: string | null;
  address?: string | null;
  key?: string;
}
export interface Chosen extends Choice {
  name: string;
  kind: Ai["kind"];
  has_key: boolean;
}
export interface Ais {
  available: Ai[];
  /** Installed, but Portable can't use them. */
  unsupported: { name: string; why: string }[];
  /** The ones it may use, first choice first. */
  chosen: Chosen[];
  balance: boolean;
}
/** What an app says about the user's account with it. */
export interface Account {
  /** Not known if it couldn't be asked. */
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
  memories: Subject[];
}
export interface Text {
  title: string;
  summary: string;
  body: string;
}
export interface Subject {
  id: string;
  title: string;
  deleted: boolean;
  before: Text | null;
  after: Text | null;
}
export interface Dream {
  id: string;
  created_at: string;
  ai: string;
  error: string | null;
  items: DreamItem[];
}

/** Another of the user's computers. */
export interface Computer {
  id: string;
  name: string;
  synced_at: string | null;
  /** Why the last try failed, if it did. */
  trouble: string | null;
}
export interface Sync {
  /** What this computer is called. */
  name: string;
  computers: Computer[];
  /** A code on show for adding one. */
  invite: { code: string; seconds: number } | null;
  /** The user's own server, if they don't use Portable's. */
  server: string | null;
  /** Whether another computer removed this one. */
  removed: boolean;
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
  apps: () => call<{ apps: App[]; found: Found[] }>("app/list"),
  connect: (kind: string) => call<Connected>("app/connect", { kind }),
  addApp: (name: string, read_only: boolean) =>
    call<{ name: string; token: string }>("app/add", { name, read_only }),
  disconnect: (app: string) => call("app/disconnect", { app }),
  tools: () => call<{ servers: ToolServer[]; found: FoundServer[] }>("tool/list"),
  addTools: (what: string, name: string, keys: Record<string, string> = {}, app?: { client_id: string; client_secret: string }) =>
    call<ToolServer>("tool/add", { what, name, keys, app }),
  importTools: (app: string, name: string) => call<ToolServer>("tool/import", { app, name }),
  signInTools: (server: string) => call<{ url: string }>("tool/sign_in", { server }).then((r) => r.url),
  switchTools: (server: string, on: boolean, tool?: string) => call("tool/switch", { server, on, tool }),
  refreshTools: (server: string) => call<ToolServer>("tool/refresh", { server }),
  toolCatalog: () => call<{ servers: KnownServer[]; back: string }>("tool/catalog"),
  toolActivity: (limit: number) => call<{ uses: ToolUse[]; more: boolean }>("tool/activity", { limit }),
  toolIcon: (server: string) => call<{ image: string | null }>("tool/icon", { server }).then((r) => r.image),
  removeTools: (server: string) => call("tool/remove", { server }),
  ais: () => call<Ais>("ai/list"),
  models: (choice: Choice) => call<{ models: string[] }>("ai/models", choice).then((r) => r.models),
  accounts: () => call<{ accounts: Record<string, Account>; reserve: number }>("ai/accounts"),
  addAi: (choice: Choice) => call("ai/add", choice),
  removeAi: (id: string) => call("ai/remove", { id }),
  arrangeAi: (order: string[], balance: boolean) => call("ai/arrange", { order, balance }),
  sync: () => call<Sync>("sync/status"),
  inviteComputer: () => call<Sync>("sync/invite"),
  cancelInvite: () => call<Sync>("sync/cancel"),
  joinComputer: (code: string) => call<Sync>("sync/join", { code }),
  removeComputer: (computer: string) => call<Sync>("sync/remove", { computer }),
  leaveComputers: () => call<Sync>("sync/leave"),
  useServer: (address: string) => call<Sync>("sync/use_server", { address }),
  dreaming: () => call<Dreaming>("dream/status"),
  automatic: (automatic: boolean) => call<Dreaming>("dream/configure", { automatic }),
  dream: () => call<Dreaming>("dream/start"),
  dreams: (limit = 20) => call<{ dreams: Dream[] }>("dream/list", { limit }).then((r) => r.dreams),
  undoDream: (item: number) => call("dream/undo", { item }),
  answerDream: (item: number, answer: string) => call("dream/answer", { item, answer }),
};

export const message = (e: unknown) => (e instanceof Error ? e.message : "Something went wrong.");
