/**
 * Object scripts of the household and office samples. Each is self-contained:
 * the entries are multi-line text properties, edited in the Properties panel,
 * one per line.
 */

const PRELUDE = `import { canvas } from "firecanvas";

const entries = (text) => String(text ?? "").split(/[;\\n]/).map((s) => s.trim()).filter(Boolean);
const label = (x, y, text, size = 12, color = "#334155ff", weight = 400) =>
  canvas.text(x, y, String(text), { size, color, weight });
const box = (x, y, w, h, fill, radius = 4) => canvas.rect(x, y, w, h, { fill, radius });
const card = (w, h, title, subtitle = "") => [
  canvas.rect(0, 0, w, h, { fill: "#ffffffff", stroke: "#1e3a8aff", strokeWidth: 2, radius: 10 }),
  label(16, 28, title, 17, "#0f172aff", 700),
  label(16, h - 12, clip(subtitle, w - 32, 10), 10, "#94a3b8ff"),
];
const clip = (text, width, size = 12) => {
  const fit = Math.max(1, Math.floor(width / (size * 0.6)));
  const s = String(text);
  return s.length > fit ? s.slice(0, fit - 1) + "…" : s;
};
const HINT = "Select to edit the entries in Properties, one per line";
`;

const object = (declarations: string, draw: string, top = "") => `${PRELUDE}${top}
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

const quoted = (text: string) => JSON.stringify(text);

/** `yyyy-mm-dd`, `days` after `today`. */
export function isoDay(today: Date, days: number): string {
  const d = new Date(today.getFullYear(), today.getMonth(), today.getDate() + days);
  const two = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}`;
}

export const budget = () =>
  object(
    `  $NUMBER("income", "Monthly income", 3200);
  $TEXTAREA("expenses", "Expenses (name amount, one per line)", "Rent 1100\\nGroceries 450\\nUtilities 180\\nTransport 140\\nPhone 60\\nLeisure 220\\nSavings 400");
  $TEXT("currency", "Currency", "€");
  $OUTPUT("expenses", "Expense rows");`,
    `  const money = (n) => n.toLocaleString("en-US", { maximumFractionDigits: 2 }) + " " + args.properties.currency;
  const rows = entries(args.properties.expenses).map((e) => {
    const m = /^(.*?)\\s*(-?[\\d.]+)$/.exec(e);
    return { item: m ? m[1] : e, amount: m ? Number(m[2]) : 0 };
  });
  args.outputs.expenses = rows;
  const income = Number(args.properties.income) || 0;
  const spent = rows.reduce((sum, r) => sum + r.amount, 0);
  const left = income - spent;
  const largest = Math.max(1, ...rows.map((r) => r.amount));
  const w = 340, h = 150 + rows.length * 24;
  return [
    ...card(w, h, "Monthly budget", "Select to edit income and expenses"),
    label(16, 54, "Income " + money(income)),
    label(180, 54, "Spent " + money(spent)),
    label(16, 80, (left >= 0 ? "Left over " : "Short by ") + money(Math.abs(left)), 16, left >= 0 ? "#15803dff" : "#b91c1cff", 700),
    ...rows.flatMap((r, i) => [
      label(16, 112 + i * 24, clip(r.item, 110)),
      box(135, 101 + i * 24, 120 * Math.max(0, r.amount) / largest, 14, "#93c5fdff"),
      label(263, 112 + i * 24, money(r.amount), 11),
    ]),
  ];`,
  );

export const chores = () =>
  object(
    `  $TEXTAREA("people", "People", "Ana\\nBen\\nChloe");
  $TEXTAREA("chores", "Chores", "Kitchen\\nBathroom\\nVacuuming\\nBins and recycling\\nLaundry\\nPlants");`,
    `  const people = entries(args.properties.people);
  const jobs = entries(args.properties.chores);
  // ISO week number: the rota moves on every Monday
  const now = new Date();
  const thursday = new Date(Date.UTC(now.getFullYear(), now.getMonth(), now.getDate()));
  thursday.setUTCDate(thursday.getUTCDate() + 4 - (thursday.getUTCDay() || 7));
  const week = Math.ceil(((thursday - Date.UTC(thursday.getUTCFullYear(), 0, 1)) / 86400000 + 1) / 7);
  const who = (job, offset) => (people.length ? people[(job + week + offset) % people.length] : "—");
  const w = 460, h = 100 + jobs.length * 28;
  return [
    ...card(w, h, "Chore rota — week " + week, HINT),
    box(12, 42, w - 24, 24, "#dbeafeff"),
    label(20, 59, "Chore", 12, "#0f172aff", 700),
    label(220, 59, "This week", 12, "#0f172aff", 700),
    label(340, 59, "Next week", 12, "#0f172aff", 700),
    ...jobs.flatMap((job, i) => [
      ...(i % 2 ? [box(12, 70 + i * 28, w - 24, 26, "#f1f5f9ff")] : []),
      label(20, 88 + i * 28, clip(job, 190)),
      label(220, 88 + i * 28, who(i, 0), 12, "#1d4ed8ff", 700),
      label(340, 88 + i * 28, who(i, 1), 12, "#64748bff"),
    ]),
  ];`,
    `$REFRESH(3600000);\n`,
  );

export const dueDates = (today: Date) =>
  object(
    `  $TEXTAREA("items", "Due (name yyyy-mm-dd, one per line)", ${quoted(
      [
        `Rent ${isoDay(today, 3)}`,
        `Electricity bill ${isoDay(today, -2)}`,
        `Car inspection ${isoDay(today, 24)}`,
        `Home insurance ${isoDay(today, 61)}`,
        `Library books ${isoDay(today, 6)}`,
        `Passport renewal ${isoDay(today, 140)}`,
      ].join("\n"),
    )});
  $OUTPUT("next", "Next due");`,
    `  const midnight = new Date(); midnight.setHours(0, 0, 0, 0);
  const due = entries(args.properties.items)
    .map((e) => {
      const m = /^(.*?)\\s*(\\d{4})-(\\d{1,2})-(\\d{1,2})$/.exec(e);
      if (!m) return { name: e, days: null, date: "no date" };
      const date = new Date(Number(m[2]), Number(m[3]) - 1, Number(m[4]));
      return { name: m[1], days: Math.round((date - midnight) / 86400000), date: date.toDateString().slice(4) };
    })
    .sort((a, b) => (a.days ?? 1e9) - (b.days ?? 1e9));
  args.outputs.next = due[0]?.name ?? null;
  const tone = (d) => (d === null ? "#94a3b8ff" : d < 0 ? "#dc2626ff" : d <= 7 ? "#d97706ff" : "#16a34aff");
  const when = (d) => (d === null ? "" : d < 0 ? -d + " days late" : d === 0 ? "today" : "in " + d + " days");
  const w = 460, h = 70 + due.length * 30;
  return [
    ...card(w, h, "Bills and due dates", HINT),
    ...due.flatMap((d, i) => [
      box(16, 46 + i * 30, 6, 22, tone(d.days), 2),
      label(32, 62 + i * 30, clip(d.name, 170), 13),
      label(220, 62 + i * 30, d.date, 12, "#64748bff"),
      label(340, 62 + i * 30, when(d.days), 12, tone(d.days), 700),
    ]),
  ];`,
    `$REFRESH(3600000);\n`,
  );

export const mealPlan = () =>
  object(
    `  $TEXTAREA("meals", "Meals (Day Dish: item, item — one per line)", "Mon Pasta with tomato sauce: pasta, tomatoes, garlic\\nTue Vegetable soup: carrots, potatoes, onions\\nWed Omelette and salad: eggs, lettuce, tomatoes\\nThu Rice and beans: rice, beans, onions\\nFri Fish and potatoes: fish, potatoes, lemon\\nSat Pizza: flour, tomatoes, cheese\\nSun Roast chicken: chicken, carrots, potatoes");
  $OUTPUT("shopping", "Shopping list");`,
    `  const days = entries(args.properties.meals).map((e) => {
    const [head, list = ""] = e.split(":");
    const [day, ...dish] = head.trim().split(/\\s+/);
    return { day, dish: dish.join(" "), items: list.split(",").map((s) => s.trim().toLowerCase()).filter(Boolean) };
  });
  // each thing once, with the number of meals that need it
  const need = new Map();
  for (const d of days) for (const item of d.items) need.set(item, (need.get(item) ?? 0) + 1);
  const shopping = [...need].sort((a, b) => a[0].localeCompare(b[0]));
  args.outputs.shopping = shopping.map(([item, meals]) => ({ item, meals }));
  const w = 600, h = 80 + Math.max(days.length * 34, shopping.length * 20 + 20);
  return [
    ...card(w, h, "Meal plan and shopping list", HINT),
    ...days.flatMap((d, i) => [
      box(16, 44 + i * 34, 44, 28, "#dbeafeff"),
      label(24, 63 + i * 34, d.day, 12, "#1d4ed8ff", 700),
      label(70, 56 + i * 34, clip(d.dish, 300), 12, "#0f172aff", 700),
      label(70, 70 + i * 34, clip(d.items.join(", "), 300, 10), 10, "#64748bff"),
    ]),
    label(400, 58, "To buy", 13, "#0f172aff", 700),
    ...shopping.flatMap(([item, meals], i) => [
      canvas.rect(400, 68 + i * 20, 11, 11, { stroke: "#475569ff", strokeWidth: 1, radius: 2 }),
      label(420, 78 + i * 20, clip(item + (meals > 1 ? "  ×" + meals : ""), 160, 12)),
    ]),
  ];`,
  );

export const kanban = () =>
  object(
    `  $TEXTAREA("todo", "To do", "Order office supplies\\nPlan the quarterly review\\nUpdate the website");
  $TEXTAREA("doing", "In progress", "Prepare the budget draft\\nInterview candidates");
  $TEXTAREA("done", "Done", "Renew software licences\\nSend the newsletter");`,
    `  const columns = [
    ["To do", entries(args.properties.todo), "#e2e8f0ff", "#475569ff"],
    ["In progress", entries(args.properties.doing), "#fde68aff", "#92400eff"],
    ["Done", entries(args.properties.done), "#bbf7d0ff", "#166534ff"],
  ];
  const cw = 200, w = 3 * cw + 32, h = 110 + Math.max(1, ...columns.map((c) => c[1].length)) * 52;
  return [
    ...card(w, h, "Team board", HINT),
    ...columns.flatMap(([name, cards, fill, ink], c) => [
      box(16 + c * cw, 44, cw - 10, 26, fill),
      label(26 + c * cw, 62, name + " (" + cards.length + ")", 12, ink, 700),
      ...cards.flatMap((text, i) => {
        const words = text.split(" ");
        const lines = [""];
        for (const word of words) {
          if ((lines.at(-1) + " " + word).trim().length > 24) lines.push(word);
          else lines[lines.length - 1] = (lines.at(-1) + " " + word).trim();
        }
        const y = 78 + i * 52;
        return [
          canvas.rect(16 + c * cw, y, cw - 10, 44, { fill: "#f8fafcff", stroke: "#cbd5e1ff", strokeWidth: 1, radius: 6 }),
          box(16 + c * cw, y, 4, 44, ink, 2),
          ...lines.slice(0, 2).map((line, n) => label(28 + c * cw, y + 18 + n * 16, line, 11)),
        ];
      }),
    ]),
  ];`,
  );

export const timeline = () =>
  object(
    `  $TEXTAREA("tasks", "Tasks (name first-last week, one per line)", "Requirements 1-2\\nDesign 2-4\\nBuild 4-9\\nTesting 8-10\\nTraining 10-11\\nGo live 12-12");
  $NUMBER("now", "Current week", 5);`,
    `  const tasks = entries(args.properties.tasks).map((e) => {
    const m = /^(.*?)\\s*(\\d+)\\s*-\\s*(\\d+)$/.exec(e);
    return m ? { name: m[1], from: Number(m[2]), to: Math.max(Number(m[2]), Number(m[3])) } : { name: e, from: 1, to: 1 };
  });
  const last = Math.max(8, ...tasks.map((t) => t.to));
  const now = Number(args.properties.now) || 1;
  const left = 160, w = 640, step = (w - left - 16) / last, h = 96 + tasks.length * 30;
  return [
    ...card(w, h, "Project timeline (weeks)", HINT),
    ...Array.from({ length: last }, (_, i) => [
      canvas.line(left + i * step, 44, left + i * step, h - 30, { color: "#e2e8f0ff", width: 1 }),
      label(left + i * step + step / 2 - 4, 58, i + 1, 10, "#64748bff"),
    ]).flat(),
    ...tasks.flatMap((t, i) => [
      label(16, 83 + i * 30, clip(t.name, 135)),
      box(left + (t.from - 1) * step + 1, 68 + i * 30, (t.to - t.from + 1) * step - 2, 20,
        t.to < now ? "#86efacff" : t.from > now ? "#bfdbfeff" : "#fbbf24ff"),
    ]),
    canvas.line(left + (now - 0.5) * step, 62, left + (now - 0.5) * step, h - 30, { color: "#dc2626ff", width: 2 }),
  ];`,
  );

export const agenda = () =>
  object(
    `  $TEXT("start", "Start time", "09:00");
  $TEXTAREA("topics", "Topics (name minutes, one per line)", "Welcome and goals 5\\nLast week's actions 10\\nSales figures 20\\nProject status 25\\nBreak 10\\nDecisions 15\\nNext steps 5");`,
    `  const [hh, mm] = String(args.properties.start).split(":").map(Number);
  let at = (hh || 0) * 60 + (mm || 0);
  const clock = (n) => String(Math.floor(n / 60) % 24).padStart(2, "0") + ":" + String(n % 60).padStart(2, "0");
  const now = new Date().getHours() * 60 + new Date().getMinutes();
  const topics = entries(args.properties.topics).map((e) => {
    const m = /^(.*?)\\s*(\\d+)$/.exec(e);
    const minutes = m ? Number(m[2]) : 0;
    const t = { name: m ? m[1] : e, from: at, minutes };
    at += minutes;
    return t;
  });
  const w = 460, h = 106 + topics.length * 30;
  return [
    ...card(w, h, "Meeting agenda", HINT),
    ...topics.flatMap((t, i) => {
      const running = now >= t.from && now < t.from + t.minutes;
      return [
        ...(running ? [box(12, 42 + i * 30, w - 24, 28, "#fef3c7ff")] : []),
        label(20, 61 + i * 30, clock(t.from), 13, "#1d4ed8ff", 700),
        label(90, 61 + i * 30, clip(t.name, 270), 13),
        label(388, 61 + i * 30, t.minutes + " min", 12, "#64748bff"),
      ];
    }),
    label(20, h - 34, "Ends " + clock(at) + " · " + topics.reduce((s, t) => s + t.minutes, 0) + " minutes", 13, "#0f172aff", 700),
  ];`,
    `$REFRESH(30000);\n`,
  );

export const invoice = (today: Date) =>
  object(
    `  $TEXT("from", "From", "Your Company Ltd");
  $TEXT("to", "Bill to", "Customer name");
  $TEXT("number", "Invoice number", ${quoted(`${today.getFullYear()}-001`)});
  $TEXT("date", "Date", ${quoted(isoDay(today, 0))});
  $TEXTAREA("items", "Items (description quantity x price, one per line)", "Consulting hours 12 x 75\\nOn-site workshop 1 x 600\\nTravel 240 x 0.45\\nSoftware licence 3 x 49");
  $NUMBER("tax", "Tax %", 19);
  $TEXT("currency", "Currency", "€");`,
    `  const money = (n) => n.toLocaleString("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 2 }) + " " + args.properties.currency;
  const items = entries(args.properties.items).map((e) => {
    const m = /^(.*?)\\s*([\\d.]+)\\s*x\\s*([\\d.]+)$/i.exec(e);
    return m ? { name: m[1], quantity: Number(m[2]), price: Number(m[3]) } : { name: e, quantity: 0, price: 0 };
  });
  const net = items.reduce((s, i) => s + i.quantity * i.price, 0);
  const tax = (net * (Number(args.properties.tax) || 0)) / 100;
  const w = 600, h = 250 + items.length * 26;
  const y = 150 + items.length * 26;
  return [
    ...card(w, h, "Invoice " + args.properties.number, HINT),
    label(430, 28, args.properties.date, 12, "#64748bff"),
    label(16, 58, "From", 10, "#94a3b8ff"), label(16, 74, args.properties.from, 13, "#0f172aff", 700),
    label(300, 58, "Bill to", 10, "#94a3b8ff"), label(300, 74, args.properties.to, 13, "#0f172aff", 700),
    box(12, 92, w - 24, 24, "#dbeafeff"),
    label(20, 109, "Description", 11, "#0f172aff", 700),
    label(300, 109, "Qty", 11, "#0f172aff", 700),
    label(380, 109, "Price", 11, "#0f172aff", 700),
    label(480, 109, "Amount", 11, "#0f172aff", 700),
    ...items.flatMap((i, n) => [
      label(20, 136 + n * 26, clip(i.name, 270)),
      label(300, 136 + n * 26, i.quantity),
      label(380, 136 + n * 26, money(i.price)),
      label(480, 136 + n * 26, money(i.quantity * i.price)),
    ]),
    canvas.line(300, y - 10, w - 16, y - 10, { color: "#94a3b8ff", width: 1 }),
    label(380, y + 10, "Net"), label(480, y + 10, money(net)),
    label(380, y + 32, "Tax " + args.properties.tax + "%"), label(480, y + 32, money(tax)),
    label(380, y + 58, "Total", 15, "#0f172aff", 700), label(480, y + 58, money(net + tax), 15, "#0f172aff", 700),
  ];`,
  );
