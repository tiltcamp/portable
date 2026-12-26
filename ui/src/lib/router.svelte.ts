// The address bar holds where you are, so back, forward and reload just work.
//   #/all  #/general  #/deleted  #/project/<name>  #/dreaming
//   #/settings/apps  #/settings/ai
// followed by /m/<id> for an open memory or /new for a blank one.

export type Section =
  | { kind: "all" | "general" | "deleted" | "dreaming" }
  | { kind: "settings"; tab: "apps" | "ai" }
  | { kind: "project"; name: string };

export interface Route {
  section: Section;
  /** The open memory's id, or "new". */
  open: string | null;
}

function parse(hash: string): Route {
  const parts = hash.replace(/^#\/?/, "").split("/");
  const kind = parts.shift();
  let section: Section = { kind: "all" };
  if (kind === "general" || kind === "deleted" || kind === "dreaming") section = { kind };
  if (kind === "settings") section = { kind, tab: parts.shift() === "ai" ? "ai" : "apps" };
  if (kind === "project" && parts.length) {
    const raw = parts.shift()!;
    try {
      section = { kind, name: decodeURIComponent(raw) };
    } catch {
      // A mangled link falls back to everything.
    }
  }
  const open = parts[0] === "new" ? "new" : parts[0] === "m" ? (parts[1] ?? null) : null;
  return { section, open };
}

export function href(section: Section, open: string | null = null) {
  const base =
    section.kind === "project" ? `project/${encodeURIComponent(section.name)}`
    : section.kind === "settings" ? `settings/${section.tab}`
    : section.kind;
  return `#/${base}${open === "new" ? "/new" : open ? `/m/${open}` : ""}`;
}

class Router {
  route = $state.raw(parse(location.hash));
  constructor() {
    addEventListener("hashchange", () => (this.route = parse(location.hash)));
  }
  go(section: Section, open: string | null = null) {
    location.hash = href(section, open);
  }
}
export const router = new Router();
