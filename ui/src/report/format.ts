/** The report as Markdown, and pages as a PDF file (D-050). Pure functions. */

export interface Section {
  title: string;
  depth: number;
  /** Rows behind the element, when it shows a table. */
  rows?: Array<Record<string, unknown>>;
  /** What it says, line by line. */
  lines: string[];
  /** The element as a PNG `data:` URL. */
  picture?: string;
}

/** Rows to put in a table: the first list of records among the values. */
export function tableOf(values: unknown[]): Array<Record<string, unknown>> | undefined {
  return values.find(
    (v): v is Array<Record<string, unknown>> =>
      Array.isArray(v) && v.length > 0 && v.every((r) => r !== null && typeof r === "object" && !Array.isArray(r)),
  );
}

const inline = (value: unknown) =>
  (value === null || value === undefined ? "" : typeof value === "object" ? JSON.stringify(value) : String(value))
    .replace(/\r?\n/g, " ")
    .replace(/([\\`*_[\]<>|#])/g, "\\$1");

const MAX_ROWS = 500;

export function markdown(title: string, date: string, sections: Section[]): string {
  const out = [`# ${inline(title)}`, "", inline(date), ""];
  for (const section of sections) {
    // a branch is quoted one level deeper
    const quote = "> ".repeat(section.depth);
    const body = [`${"#".repeat(Math.min(6, 2 + section.depth))} ${inline(section.title)}`, ""];
    if (section.rows) {
      const columns = [...new Set(section.rows.flatMap((r) => Object.keys(r)))];
      body.push(`| ${columns.map(inline).join(" | ")} |`, `|${columns.map(() => "---|").join("")}`);
      for (const row of section.rows.slice(0, MAX_ROWS)) body.push(`| ${columns.map((c) => inline(row[c])).join(" | ")} |`);
      if (section.rows.length > MAX_ROWS) body.push("", `${section.rows.length - MAX_ROWS} more rows`);
      body.push("");
    } else if (section.lines.length) {
      for (const line of section.lines) body.push(`${inline(line)}  `);
      body.push("");
    }
    if (section.picture && !section.rows) body.push(`![${inline(section.title)}](${section.picture})`, "");
    out.push(...body.map((line) => `${quote}${line}`.trimEnd() + (line.endsWith("  ") ? "  " : "")), "");
  }
  return out.join("\n").replace(/\n{3,}/g, "\n\n") + "\n";
}

export interface Page {
  jpeg: Uint8Array;
  /** Pixels of the picture. */
  width: number;
  height: number;
}

/** A4 in points. */
export const A4 = { width: 595.28, height: 841.89 };

/** A PDF with one picture filling each A4 page. */
export function pdf(pages: Page[]): Uint8Array {
  const encoder = new TextEncoder();
  const chunks: Uint8Array[] = [];
  const offsets: number[] = [];
  let length = 0;
  const write = (part: string | Uint8Array) => {
    const bytes = typeof part === "string" ? encoder.encode(part) : part;
    chunks.push(bytes);
    length += bytes.length;
  };
  const object = (id: number, ...parts: Array<string | Uint8Array>) => {
    offsets[id] = length;
    write(`${id} 0 obj\n`);
    parts.forEach(write);
    write("\nendobj\n");
  };
  write("%PDF-1.4\n%âãÏÓ\n");
  object(1, "<< /Type /Catalog /Pages 2 0 R >>");
  object(2, `<< /Type /Pages /Count ${pages.length} /Kids [${pages.map((_, i) => `${3 + i * 3} 0 R`).join(" ")}] >>`);
  pages.forEach((page, i) => {
    const id = 3 + i * 3;
    object(id, `<< /Type /Page /Parent 2 0 R /MediaBox [0 0 ${A4.width} ${A4.height}] /Resources << /XObject << /I ${id + 2} 0 R >> >> /Contents ${id + 1} 0 R >>`);
    const content = `q ${A4.width} 0 0 ${A4.height} 0 0 cm /I Do Q`;
    object(id + 1, `<< /Length ${content.length} >>\nstream\n${content}\nendstream`);
    object(
      id + 2,
      `<< /Type /XObject /Subtype /Image /Width ${page.width} /Height ${page.height} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length ${page.jpeg.length} >>\nstream\n`,
      page.jpeg,
      "\nendstream",
    );
  });
  const table = length;
  const count = 3 + pages.length * 3;
  write(`xref\n0 ${count}\n0000000000 65535 f \n`);
  for (let id = 1; id < count; id++) write(`${String(offsets[id]).padStart(10, "0")} 00000 n \n`);
  write(`trailer\n<< /Size ${count} /Root 1 0 R >>\nstartxref\n${table}\n%%EOF\n`);
  const file = new Uint8Array(length);
  let at = 0;
  for (const chunk of chunks) {
    file.set(chunk, at);
    at += chunk.length;
  }
  return file;
}
