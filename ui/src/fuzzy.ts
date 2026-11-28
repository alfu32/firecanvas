/** Fuzzy matching for the command panel. */

/**
 * Score `text` against `query`: every query character must appear in order
 * (spaces ignored). Word starts and unbroken runs score higher; earlier and
 * shorter matches win ties. `null` when it does not match.
 */
export function fuzzyScore(query: string, text: string): number | null {
  const q = query.toLowerCase().replace(/\s+/g, "");
  if (q === "") return 0;
  const t = text.toLowerCase();
  const startsWord = (i: number) => i === 0 || /[\s._\-/:]/.test(t[i - 1]);
  let score = 0;
  let from = 0;
  let previous = -2;
  for (const ch of q) {
    let at = t.indexOf(ch, from);
    if (at < 0) return null;
    // prefer continuing the run, else a later word start, over a stray letter
    if (at !== previous + 1) {
      for (let i = at; i >= 0; i = t.indexOf(ch, i + 1)) {
        if (startsWord(i)) {
          at = i;
          break;
        }
      }
    }
    score += 1 + (at === previous + 1 ? 5 : 0) + (startsWord(at) ? 8 : 0) - Math.min(3, (at - from) / 10);
    previous = at;
    from = at + 1;
  }
  return score - t.length / 100;
}

/** Items matching `query`, best first; their given order when the query is empty. */
export function fuzzyFilter<T>(items: T[], query: string, text: (item: T) => string[]): T[] {
  if (query.trim() === "") return items;
  return items
    .map((item, index) => {
      const scores = text(item).map((s) => fuzzyScore(query, s)).filter((s): s is number => s !== null);
      return { item, index, score: scores.length ? Math.max(...scores) : null };
    })
    .filter((r) => r.score !== null)
    .sort((a, b) => b.score! - a.score! || a.index - b.index)
    .map((r) => r.item);
}
