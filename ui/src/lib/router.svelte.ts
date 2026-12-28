// The address bar holds where you are, so back, forward and reload just work.
//   #/memory/all  #/memory/general  #/memory/deleted  #/memory/project/<name>
// followed by /m/<id> for an open memory, /new for a blank one or /dreaming, and
//   #/tools  #/apps  #/settings

export type Area = "memory" | "tools" | "apps" | "settings";

/** Which memories to list. */
export type Scope = { kind: "all" | "general" | "deleted" } | { kind: "project"; name: string };

export interface Route {
  area: Area;
  scope: Scope;
  /** The open memory's id, "new" or "dreaming". */
  open: string | null;
}

export const ALL: Scope = { kind: "all" };

function parse(hash: string): Route {
  const parts = hash.replace(/^#\/?/, "").split("/");
  const area = parts.shift();
  if (area === "tools" || area === "apps" || area === "settings") return { area, scope: ALL, open: null };
  let scope = ALL;
  const kind = parts.shift();
  if (kind === "general" || kind === "deleted") scope = { kind };
  if (kind === "project" && parts.length) {
    const raw = parts.shift()!;
    try {
      scope = { kind, name: decodeURIComponent(raw) };
    } catch {
      // A mangled link falls back to everything.
    }
  }
  const open = parts[0] === "new" || parts[0] === "dreaming" ? parts[0] : parts[0] === "m" ? (parts[1] ?? null) : null;
  return { area: "memory", scope, open };
}

export const memories = (scope: Scope, open: string | null = null) =>
  `#/memory/${scope.kind === "project" ? `project/${encodeURIComponent(scope.name)}` : scope.kind}${open === "new" || open === "dreaming" ? `/${open}` : open ? `/m/${open}` : ""}`;

class Router {
  route = $state.raw(parse(location.hash));
  constructor() {
    addEventListener("hashchange", () => (this.route = parse(location.hash)));
  }
  go(scope: Scope, open: string | null = null) {
    location.hash = memories(scope, open);
  }
}
export const router = new Router();
