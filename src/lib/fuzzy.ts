/* Dependency-free subsequence fuzzy matcher (boring > clever). Scores how well
 * `query` matches `text`: contiguous runs and word-boundary hits rank higher.
 * Returns null when the query isn't a subsequence of the text. */
export interface FuzzyResult {
  score: number;
  /** Indices in `text` that matched, for highlighting. */
  matched: number[];
}

export function fuzzyMatch(query: string, text: string): FuzzyResult | null {
  const q = query.toLowerCase();
  const t = text.toLowerCase();
  if (q.length === 0) return { score: 0, matched: [] };

  let qi = 0;
  let score = 0;
  let prevIdx = -1;
  const matched: number[] = [];

  for (let ti = 0; ti < t.length && qi < q.length; ti++) {
    if (t[ti] !== q[qi]) continue;
    matched.push(ti);
    // Reward contiguity and word-boundary starts.
    if (prevIdx === ti - 1) score += 6;
    else score += 1;
    const isBoundary = ti === 0 || /[\s/._-]/.test(t[ti - 1]);
    if (isBoundary) score += 8;
    if (ti === 0) score += 4;
    prevIdx = ti;
    qi++;
  }

  if (qi < q.length) return null;
  // Prefer shorter targets and earlier first-hit.
  score -= text.length * 0.05;
  score -= matched[0] * 0.5;
  return { score, matched };
}
