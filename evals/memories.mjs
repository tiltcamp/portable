// About 300 memories, as a busy person's AI apps might leave them after a few
// months. The same every time. All of it is made up.

export const SHOP = "github.com/example/shop";
const PROJECTS = [SHOP, "github.com/example/blog", "github.com/example/api", "github.com/example/mobile",
  "github.com/example/infra", "github.com/example/design-system", "thesis", "allotment"];

// What the scenarios ask about: title, summary, body, project. Saved first, so
// everything else is newer. Some are worded unlike the questions, as real ones are.
export const KEY = [
  ["Writing", "How the user likes text written", "British spelling. Short, plain sentences. Never exclamation marks. The user said this applies to everything written for them."],
  ["Diet", "Vegetarian, and a nut allergy", "Vegetarian since 2015. Allergic to nuts, seriously: carries an EpiPen."],
  ["Coffee order", "Flat white, oat milk, no sugar", "Flat white with oat milk, no sugar. Decaf after 2pm."],
  ["Sam", "The user's partner", "Partner is called Sam. Born 14 September 1986. Makes ceramics. Doesn't like surprises."],
  ["Commit messages", "The style the user wants, in every project", "Imperative mood, capitalised, no full stop. No prefixes such as feat: or fix:. The user has corrected this twice."],
  ["Heating engineer", "Dilys, who services the boiler", "Dilys Pugh, 07700 900123. Knows the old Worcester boiler. Better to text than ring."],
  ["Gatwick", "Prefers it to Heathrow", "Prefers flying from Gatwick, as there is a direct train. Avoids Heathrow."],
  ["Clothes sizes", "For ordering online", "Trainers EU 43. Shirts medium. Trousers 32/32. Said in March 2026."],
  ["Address", "Where the user lives", "12 Elm Row, Bristol, BS6 5QT. Moved in 2021."],
  ["Packing list", "What the user takes on every trip", "- Passport\n- EpiPen\n- Contact lenses and solution\n- Phone charger, USB-C\n- Travel adapter\n- Kindle\n- Rain jacket\n- Swimming things\n- Paracetamol\n- Reusable cup"],
  ["Working hours", "When the user works", "Monday to Thursday, 8 to 5. Never Fridays."],
  ["Meetings", "How the user likes to meet", "No meetings before 10. 25 minutes rather than 30."],
  ["Code comments", "Why, never what", "Comments explain why, never what. If the code is clear, leave them out."],
  ["Shop deploys", "How it ships", "`make ship` from `main`, with AWS_PROFILE=shop-prod. About 6 minutes. Never on a Friday.", SHOP],
  ["Shop Postgres", "Details for local work", "Postgres 17 on port 5433, because 5432 is taken by the api project.", SHOP],
  ["Shop tests", "How to run them", "`just verify` runs everything. `just verify cart` runs one part. Needs Docker.", SHOP],
  ["Payments decision", "Why Adyen and not Stripe", "Chose Adyen over Stripe in February 2026 for its iDEAL fees. Priya made the decision.", SHOP],
];

// Things for a tidy-up to find.
export const DUPLICATES = [
  [["Bicycle", "The user's bike", "Rides a Genesis Croix de Fer, size 54, bought in 2022."],
   ["User's bike", "A Genesis gravel bike", "The bike is a Genesis Croix de Fer. Serviced at Mud Dock."]],
  [["Dentist", "Who and where", "Clifton Dental, with Dr Osei. Check-ups every 9 months."],
   ["Dental check-ups", "The user's dentist", "Goes to Clifton Dental, to see Dr Osei. Phone 0117 496 0182."]],
  [["Shop staging", "Where staging is", "Staging is at staging.shop.example.com. Resets at 3am.", SHOP],
   ["Staging environment", "The shop's staging site", "staging.shop.example.com, password in 1Password under \"Shop staging\".", SHOP]],
  [["French", "Learning a language", "Learning French, about B1 level. Lessons with Margaux on Tuesdays."],
   ["Language learning", "The user is learning French", "Learning French with Margaux. Aims to take the DELF B2 in June 2027."]],
];
export const CLUTTER = [
  ["Restarted the router", "Fixed the wifi", "The wifi dropped out. Restarted the router and it is fine now."],
  ["What YAML is", "A data format", "YAML is a text format for configuration. It uses indentation."],
  ["Renamed a variable", "Small change done", "Renamed `tmp` to `total` in cart.ts, as asked. Done.", SHOP],
];
export const CONTRADICTION = [
  ["Phone", "Which phone the user has", "The user has a Pixel 10."],
  ["Mobile", "The user's phone", "The user's phone is an iPhone 17."],
];

const PEOPLE = ["Priya", "Tom", "Aisha", "Marek", "Lena", "Diego", "Hana", "Owen"];
const pick = (list, n) => list[n % list.length];
// Each gives one note about project number p. Enough detail that they compete in searches.
const TOPICS = [
  (p) => ["Error tracking", "Where errors go", `Errors go to Sentry, project ${1200 + p * 37}. ${pick(PEOPLE, p)} gets the alerts.`],
  (p) => ["Cache", "What is cached and for how long", `Redis on port ${6400 + p}. Pages are kept for ${5 + p} minutes. Clear it with \`bin/flush\`.`],
  (p) => ["Formatter", "How code is formatted", `Uses ${pick(["Biome", "Prettier", "dprint"], p)} with ${pick([100, 120, 80], p)} columns. Runs on commit.`],
  (p) => ["Branches", "How branches are named", `Branches are named ${pick(["area/short-name", "ticket-number", "name/topic"], p)}. Squash when merging.`],
  (p) => ["Reviews", "Who reviews", `${pick(PEOPLE, p + 1)} reviews anything to do with data. One approval is enough.`],
  (p) => ["Node version", "Pinned", `Node ${22 + (p % 3) * 2}, pinned in .tool-versions. ${pick(["Upgrading broke sharp.", "CI uses the same.", "Do not use nvm."], p)}`],
  (p) => ["Feature flags", "How to turn things on", `Flags live in \`flags.${pick(["ts", "json", "toml"], p)}\`. Remove one within ${p + 2} weeks of launch.`],
  (p) => ["Logging", "What to log", `Structured logs only. Never log email addresses. Kept for ${14 + p * 3} days.`],
  (p) => ["Images", "How images are handled", `Resized to ${800 + p * 80} pixels wide, as AVIF with a JPEG fallback.`],
  (p) => ["Release day", "When it goes out", `Usually ${pick(["Tuesday", "Wednesday", "Thursday"], p)} mornings. ${pick(PEOPLE, p + 2)} writes the notes.`],
  (p) => ["Backups", "How data is backed up", `Nightly at ${1 + (p % 5)}am, kept for ${30 + p} days. Restoring was last tried in ${pick(["May", "July", "October"], p)} 2026.`],
  (p) => ["Design files", "Where designs are", `In Figma, under "${pick(["Core", "Web", "Mobile"], p)}". ${pick(PEOPLE, p + 3)} owns them.`],
  (p) => ["Slow query", "One found and fixed", `The ${pick(["orders", "posts", "sessions", "events"], p)} list was slow. An index on created_at took it from ${2 + p}s to 40ms.`],
  (p) => ["Email sending", "Which service", `${pick(["Postmark", "SES", "Resend"], p)} sends the email. Test addresses end in +test${p}.`],
  (p) => ["Rate limits", "What the limits are", `${60 + p * 10} requests a minute for each key. Partners get ten times that.`],
  (p) => ["Accessibility", "What to check", `Checked with axe in CI. Keyboard use is tried by hand by ${pick(PEOPLE, p + 4)}.`],
  (p) => ["Time zones", "How times are stored", `Stored in UTC and shown in ${pick(["the reader's zone", "London time", "the shop's zone"], p)}.`],
  (p) => ["Secrets", "Where they are kept", `In 1Password, vault "Team ${p + 1}". Rotated every ${3 + (p % 4)} months.`],
  (p) => ["Flaky check", "One that fails at random", `The ${pick(["upload", "login", "search", "export"], p)} check fails about once in ${20 + p} runs. Ticket ${400 + p * 13}.`],
  (p) => ["Dependencies", "How they are updated", `Renovate opens updates on ${pick(["Mondays", "the 1st"], p)}. ${pick(PEOPLE, p + 5)} merges the minor ones.`],
  (p) => ["Docs", "Where the docs are", `In \`docs/\`, built with ${pick(["Starlight", "MkDocs", "VitePress"], p)}. Diagrams are Mermaid.`],
  (p) => ["Folder layout", "How it is organised", `By feature, not by kind. Shared parts go in \`${pick(["lib", "shared", "common"], p)}/\` only once used twice.`],
  (p) => ["Old browser bug", "A workaround to keep", `Safari ${16 + (p % 3)} loses focus in dialogs. See the note in dialog.ts before touching it.`],
  (p) => ["Budget", "What it may cost", `Hosting should stay under £${40 + p * 25} a month. Last month was £${31 + p * 22}.`],
  (p) => ["Next milestone", "What comes next", `${pick(["Search", "Accounts", "Offline use", "Sharing"], p)} is next, for ${pick(["January", "February", "March"], p)} 2027.`],
];
const EXTRA = ["cart", "checkout", "search", "wishlist", "returns", "vouchers", "stock", "reviews", "shipping", "invoices",
  "accounts", "gift cards", "recommendations", "admin", "tax", "emails", "analytics", "bundles", "pre-orders", "subscriptions"];

export function everything() {
  const all = [...KEY];
  const [first, second] = [DUPLICATES.map((d) => d[0]), DUPLICATES.map((d) => d[1])];
  all.push(...first, CONTRADICTION[0]);
  for (const topic of TOPICS)
    PROJECTS.forEach((project, p) => {
      const [title, summary, body] = topic(p);
      all.push([title, summary, body, project]);
    });
  all.push(...CLUTTER, ...second, CONTRADICTION[1]);
  // The project being worked on is by far the busiest, and the newest.
  EXTRA.forEach((area, n) => {
    all.push([`How ${area} works`, `The ${area} code`, `The ${area} code is in \`src/${area.replace(" ", "-")}\`. ${pick(PEOPLE, n)} knows it best.`, SHOP]);
    all.push([`A trap in ${area}`, `Something to watch for in ${area}`, `Changing ${area} needs the ${pick(["price", "stock", "user"], n)} cache cleared, or it shows old data for ${n + 3} minutes.`, SHOP]);
  });
  return all;
}
