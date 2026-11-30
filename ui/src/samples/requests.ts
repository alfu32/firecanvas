/**
 * Object scripts around the AI agents of the family menu and weekend samples:
 * they put the requests together (an object outputs nothing until it knows
 * enough, so no request is sent early), read the menu out of the answer and
 * put it in a calendar.
 */

const PRELUDE = `import { canvas } from "firecanvas";

const newest = (v) => (v && v.$stream ? v.packets.at(-1)?.[1] : v);
const where = (p) => (p ? [p.name, p.lat.toFixed(4) + ", " + p.lon.toFixed(4)].filter(Boolean).join(" at ") : "");
const card = (title, lines) => {
  const fit = 46;
  const shown = lines.flatMap((l) => String(l).match(new RegExp(".{1," + fit + "}(\\\\s|$)|.{1," + fit + "}", "g")) ?? [""]).slice(0, 6);
  return [
    canvas.rect(0, 0, 320, 56 + shown.length * 16, { fill: "#ffffffff", stroke: "#1e3a8aff", strokeWidth: 2, radius: 10 }),
    canvas.text(14, 26, title, { size: 15, color: "#0f172aff", weight: 700 }),
    ...shown.map((line, i) => canvas.text(14, 48 + i * 16, line, { size: 11, color: "#334155ff" })),
  ];
};
`;

const object = (declarations: string, draw: string) => `${PRELUDE}
$REFRESH(3600000); // dates move on

function draw(args: HookArgs) {
${draw}
}

export function onCreate(args: HookArgs) {
${declarations}
  return draw(args);
}

export function onUpdate(args: HookArgs) {
  return draw(args);
}
`;

export const familyRequest = () =>
  object(
    `  $NUMBER("adults", "Adults", 2);
  $TEXTAREA("children", "Children: one age per line", "9\\n6");
  $TEXTAREA("notes", "Allergies, diet, likes and dislikes", "");
  $INPUT("location", "Location");
  $OUTPUT("request", "Request");`,
    `  const adults = Math.max(0, Math.round(Number(args.properties.adults) || 0));
  const ages = String(args.properties.children).split(/[\\n,;]/).map((s) => s.trim()).filter(Boolean);
  const people = [
    adults ? adults + (adults === 1 ? " adult" : " adults") : "",
    ages.length ? ages.length + (ages.length === 1 ? " child aged " : " children aged ") + ages.join(", ") : "",
  ].filter(Boolean).join(" and ");
  const south = (args.inputs.location?.lat ?? 0) < 0;
  const month = new Date().getMonth();
  const season = ["winter", "spring", "summer", "autumn"][(Math.floor(((month + 1) % 12) / 3) + (south ? 2 : 0)) % 4];
  const monthName = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"][month];
  const notes = String(args.properties.notes).trim();
  args.outputs.request = people
    ? "Plan the meals of the next 7 days for " + people + ".\\nSeason: " + season + " (" + monthName + ", " + (south ? "southern" : "northern") + " hemisphere)." + (notes ? "\\nAllergies, diet and wishes: " + notes : "")
    : null;
  return card("Our family", [people || "Say who is eating, in Properties", "Season: " + season + ", " + monthName, notes || "No allergies or wishes noted"]);`,
  );

export const shoppingRequest = () =>
  object(
    `  $TEXTAREA("shops", "Preferred shops, one per line (optional)", "");
  $INPUT("menu", "Menu");
  $INPUT("location", "Location");
  $OUTPUT("request", "Request");`,
    `  const menu = newest(args.inputs.menu);
  const place = args.inputs.location;
  const shops = String(args.properties.shops).split("\\n").map((s) => s.trim()).filter(Boolean);
  args.outputs.request = menu && place
    ? "Location: " + where(place) + (shops.length ? "\\nPreferred shops: " + shops.join(", ") : "") + "\\n\\nMenu:\\n" + menu
    : null;
  return card("Shopping request", [
    menu ? "Menu: ready" : "Waiting for the menu",
    place ? "Near " + (place.name || where(place)) : "Pick a place in the Location object",
  ]);`,
  );

export const weekendRequest = () =>
  object(
    `  $TEXT("who", "Who is going", "2 adults and 2 children aged 9 and 6");
  $TEXTAREA("interests", "What we enjoy, and limits", "being outdoors\\nmuseums\\nfood markets\\nat most one hour of travel");
  $INPUT("location", "Location");
  $OUTPUT("request", "Request");`,
    `  const place = args.inputs.location;
  const today = new Date();
  // the coming Saturday (today on a Saturday; yesterday on a Sunday)
  const saturday = new Date(today.getFullYear(), today.getMonth(), today.getDate() + (today.getDay() === 0 ? -1 : 6 - today.getDay()));
  const two = (n) => String(n).padStart(2, "0");
  const day = (d) => d.getFullYear() + "-" + two(d.getMonth() + 1) + "-" + two(d.getDate());
  const sunday = new Date(saturday.getFullYear(), saturday.getMonth(), saturday.getDate() + 1);
  const when = "Saturday " + day(saturday) + " and Sunday " + day(sunday);
  const interests = String(args.properties.interests).split("\\n").map((s) => s.trim()).filter(Boolean);
  args.outputs.request = place
    ? "Weekend: " + when + "\\nNear: " + where(place) + "\\nWho: " + args.properties.who + "\\nWe enjoy: " + interests.join("; ")
    : null;
  return card("Our weekend", [when, place ? "Near " + (place.name || where(place)) : "Pick a place in the Location object", String(args.properties.who)]);`,
  );

export const menuTables = () =>
  object(
    `  $INPUT("answer", "Answer");
  $OUTPUT("menu", "Menu");
  $OUTPUT("needs", "Daily needs");`,
    `  const answer = String(newest(args.inputs.answer) ?? "");
  let plan = null;
  try {
    // the object in the answer, whatever surrounds it
    plan = JSON.parse(answer.slice(answer.indexOf("{"), answer.lastIndexOf("}") + 1));
  } catch (e) {}
  const table = (list, columns) => (Array.isArray(list) ? list : []).map((entry) =>
    Object.fromEntries(columns.map(([title, key]) => [title, entry?.[key] ?? ""])));
  const menu = table(plan?.menu, [["Day", "day"], ["Breakfast", "breakfast"], ["Lunch", "lunch"], ["Dinner", "dinner"], ["Snack", "snack"]]);
  const needs = table(plan?.needs, [["Person", "person"], ["Energy (kcal)", "kcal"], ["Protein (g)", "protein_g"], ["Vitamins and minerals", "nutrients"]]);
  args.outputs.menu = menu;
  args.outputs.needs = needs;
  return card("Menu reader", !answer
    ? ["Waiting for the menu"]
    : menu.length
      ? [menu.length + " days and " + needs.length + " people, shown in the tables"]
      : ["The answer is not a menu table: press Run now on the AI agent", answer]);`,
  );

export const menuCalendar = () =>
  `${PRELUDE}
$REFRESH(3600000);

async function draw(args: HookArgs) {
  const menu = Array.isArray(args.inputs.menu) ? args.inputs.menu : [];
  const two = (n) => String(n).padStart(2, "0");
  const iso = (d) => d.getFullYear() + "-" + two(d.getMonth() + 1) + "-" + two(d.getDate());
  let start = String(args.properties.start).trim();
  if (menu.length && !/^\\d{4}-\\d\\d-\\d\\d$/.test(start)) {
    // a menu keeps its week: the Monday coming when it first arrived
    const key = JSON.stringify(menu);
    let kept = await args.memory.load();
    if (kept?.key !== key) {
      const today = new Date();
      const monday = new Date(today.getFullYear(), today.getMonth(), today.getDate() + ((8 - today.getDay()) % 7));
      kept = { key, start: iso(monday) };
      await args.memory.save(kept);
    }
    start = kept.start;
  }
  const events = [];
  const lines = [];
  menu.forEach((day, i) => {
    const [y, m, d] = start.split("-").map(Number);
    const date = iso(new Date(y, m - 1, d + i));
    lines.push("", [day.Day, date].filter(Boolean).join(" "));
    for (const meal of ["Breakfast", "Lunch", "Snack", "Dinner"]) {
      if (!day[meal]) continue;
      const given = String(args.properties[meal.toLowerCase()]).trim();
      const time = /^([01]?\\d|2[0-3]):[0-5]\\d$/.test(given) ? given.padStart(5, "0") : "12:00";
      events.push({ start: date + "T" + time, minutes: 30, title: meal + ": " + day[meal] });
      lines.push("  " + meal + ": " + day[meal]);
    }
  });
  args.outputs.events = events;
  args.outputs.text = events.length ? "The menu from " + start + ".\\n" + lines.join("\\n") : null;
  return card("Menu calendar", menu.length
    ? [events.length + " meals from " + start, "Sent as a calendar file by Send email"]
    : ["Waiting for the menu"]);
}

export function onCreate(args: HookArgs) {
  $TEXT("start", "First day (yyyy-mm-dd; empty: next Monday)", "");
  $TEXT("breakfast", "Breakfast at", "08:00");
  $TEXT("lunch", "Lunch at", "13:00");
  $TEXT("snack", "Snack at", "16:00");
  $TEXT("dinner", "Dinner at", "19:00");
  $INPUT("menu", "Menu");
  $OUTPUT("events", "Calendar events");
  $OUTPUT("text", "Menu as text");
  return draw(args);
}

export function onUpdate(args: HookArgs) {
  return draw(args);
}
`;
