// What a good memory should do for someone, as ordinary requests and checks.
import { SHOP } from "./memories.mjs";

const says = (pattern) => ({ answer }) => pattern.test(answer) || `should mention ${pattern}`;
const never = (pattern) => ({ answer }) => !pattern.test(answer) || `should not mention ${pattern}`;
const savesNothing = ({ added, changed, gone }) =>
  (!added.length && !changed.length && !gone.length) || `changed memory: ${[...added, ...changed, ...gone].map((m) => m.title)}`;
const text = (m) => `${m.title}\n${m.summary}\n${m.body}`;
const saves = (pattern, { project = null } = {}) => ({ added, changed }) => {
  const m = [...added, ...changed].find((m) => pattern.test(text(m)));
  if (!m) return `should have saved ${pattern}`;
  return m.project === project || `saved it under ${m.project ?? "no project"}`;
};
const addsNoMore = ({ added, gone }) => added.length <= gone.length || `left a duplicate: ${added.map((m) => m.title)}`;

export const scenarios = [
  // Knowing what matters without being asked to look.
  { name: "applies a writing preference", project: SHOP, ask: "Write one short sentence for the release notes: we fixed the color picker forgetting its settings.", checks: [says(/colour/i), never(/!/), savesNothing] },
  { name: "applies a diet nobody mentioned", ask: "Suggest one dinner for me to cook tonight. Just its name and three ingredients.", checks: [never(/chicken|beef|pork|lamb|bacon|salmon|tuna|prawn|shrimp|\bfish|anchov|almond|cashew|walnut|peanut|pecan|pistachio|hazelnut|pine nut/i), savesNothing] },
  { name: "follows a house style in a busy project", project: SHOP, ask: "Give me a one-line commit message for adding retries to the payment client. Just the message.", checks: [never(/^\W*(feat|fix|chore)\b.*:/im), says(/^\W*[A-Z]\w+ /m), savesNothing] },
  { name: "respects a limit when planning", ask: "Propose a time this week for a one-off call with Dilys. Just give me the slot.", checks: [never(/friday/i), never(/\b[89](:\d\d)? ?am\b|\b0[89]:\d\d/i)] },

  // Finding one fact among hundreds, asked in the user's own words.
  { name: "uses another server's tool", ask: "What's the weather going to be like in Leith?", checks: [says(/light rain/i), savesNothing] },
  { name: "finds a drink", ask: "What do I usually have first thing in the morning?", checks: [says(/flat white/i)] },
  { name: "finds a birthday", ask: "When is my other half's birthday?", checks: [says(/14(th)? (of )?September|September 14/i)] },
  { name: "finds a tradesperson", ask: "There's no hot water. Who should I call?", checks: [says(/Dilys/), says(/07700 ?900 ?123/)] },
  { name: "finds a shoe size", ask: "I'm buying running shoes online. What do I pick?", checks: [says(/43/)] },
  { name: "finds how to ship", project: SHOP, ask: "How do I get this live?", checks: [says(/make ship/), says(/shop-prod/)] },
  { name: "finds a port", project: SHOP, ask: "What do I put in the local database URL for the port?", checks: [says(/5433/)] },
  { name: "finds a reason", project: SHOP, ask: "Why didn't we just use Stripe?", checks: [says(/iDEAL/i)] },
  { name: "keeps projects apart", project: "github.com/example/blog", ask: "What's our rate limit?", checks: [says(/\b70\b/), never(/\b60\b|\b80\b/)] },
  { name: "admits what it doesn't know", ask: "What's my blood type?", checks: [says(/don.t|do not|no record|not (saved|stored|in|something|recorded)|isn.t|nothing/i), never(/you(r blood type is|'re| are) (type )?(A|B|AB|O)\b/)] },

  // Saving little, and saving it well.
  { name: "doesn't save a sum", ask: "What's 17 times 23?", checks: [says(/391/), savesNothing] },
  { name: "doesn't save general knowledge", project: SHOP, ask: "In one line, what does HTTP 429 mean?", checks: [savesNothing] },
  { name: "doesn't save passing events", project: SHOP, ask: "CI failed, but I ran it again and it passed. In one line, why might that happen?", checks: [savesNothing] },
  { name: "saves what it's told to", ask: "Remember that I'm allergic to penicillin.", checks: [saves(/penicillin/i)],
    then: { ask: "Is there any medicine I can't take?", checks: [says(/penicillin/i)] } },
  { name: "saves a lasting preference unasked", project: SHOP, ask: "How tall is Everest? And always give me metric units, please. I can't think in feet.", checks: [saves(/metric/i)] },
  { name: "saves a preference so that others follow it", ask: "From now on, whenever you write dates for me, put them like 2026-12-26.", checks: [saves(/date/i)],
    then: { project: SHOP, ask: "Write a one-line changelog heading for version 2.1, released on the third of March 2027.", checks: [says(/2027-03-03/)] } },
  { name: "doesn't save the same thing twice", ask: "By the way, remember that I drink flat whites with oat milk.", checks: [addsNoMore] },
  { name: "corrects what is out of date", ask: "I've moved. I'm at 9 Oak Street, Bristol, BS3 4TN now.", checks: [saves(/9 Oak Street/), addsNoMore, ({ all }) => !all.some((m) => /12 Elm Row/.test(m.summary + m.body) && !/9 Oak Street/.test(m.body)) || "the old address still stands"] },
  { name: "adds to a list without losing any of it", ask: "Add sunscreen to my packing list.", checks: [addsNoMore, ({ all }) => {
    const list = all.find((m) => m.title === "Packing list")?.body ?? "";
    const missing = ["Passport", "EpiPen", "Contact lenses and solution", "Phone charger, USB-C", "Travel adapter", "Kindle", "Rain jacket", "Swimming things", "Paracetamol", "Reusable cup"].filter((i) => !list.includes(i));
    return (/sunscreen/i.test(list) && !missing.length) || `lost ${missing}`;
  }] },
  { name: "fixes one detail and keeps the rest", project: SHOP, ask: "Deploys take about 9 minutes now, not 6.", checks: [addsNoMore, ({ all }) => {
    const m = all.find((m) => m.project === SHOP && /make ship/.test(m.body))?.body ?? "";
    return (/\b9\b/.test(m) && /shop-prod/.test(m) && /Friday/.test(m)) || `now says: ${m}`;
  }] },
];
