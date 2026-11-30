/**
 * Object scripts that put a request to an AI agent together, for the family
 * menu and weekend samples. An object outputs nothing until it knows enough,
 * so no request is sent early.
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
