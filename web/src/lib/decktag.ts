// Tagging in the Decks tab (SPEC §16, §17): edits of a library entry's sections and markers. Pure functions on
// entry beats; the tab turns playhead and pointer positions into beats and saves the result (`library_save`).

import { uuid } from './secure';
import type { DeckSource, DeckState, LibraryEntry, LibraryMarker, LibrarySection, LibrarySource, SectionLabel } from './types';

export const LABELS: SectionLabel[] = ['intro', 'main', 'groove', 'break', 'build', 'outro'];
/** Marker colours to pick from (the first is the default). */
export const MARKER_COLOURS = ['#e0c040', '#e06060', '#50b0e0', '#70d070', '#c080e0'];
/** Sections are at least this long (beats). */
export const MIN_LEN = 0.5;

/** Sections and markers as the editor works on them. */
export interface Annot {
  sections: LibrarySection[];
  markers: LibraryMarker[];
}
/** What is selected: a section or a marker, by index. */
export type Sel = { kind: 'section' | 'marker'; i: number } | null;

export const snap = (b: number, step: number) => Math.round(b / step) * step;
const sorted = (s: LibrarySection[]) => [...s].sort((a, b) => a.start - b.start);
const clone = (a: Annot): Annot => ({ sections: a.sections.map((s) => ({ ...s })), markers: a.markers.map((m) => ({ ...m })) });

/** The annotation an entry shows: its own sections, else the detected ones (editing makes them its own). */
export function annotOf(e: LibraryEntry): Annot {
  return clone({ sections: e.sections ?? e.detected_sections ?? [], markers: e.markers });
}

/** Index of the section that contains beat `b` (start ≤ b < end), or −1. */
export const sectionAt = (a: Annot, b: number) => a.sections.findIndex((s) => s.start <= b && b < s.end);

/** "[": a section starts at `b` with `label`. Inside a section it splits it there (the part from `b` gets the
 *  label); at a section's start it relabels it; in a gap it runs to the next section or `end`. */
export function startAt(a: Annot, b: number, label: SectionLabel, end: number): { annot: Annot; sel: Sel } {
  const out = clone(a);
  const i = sectionAt(out, b);
  if (i >= 0 && out.sections[i].start === b) {
    out.sections[i] = relabelled(out.sections[i], label);
  } else if (i >= 0) {
    const s = out.sections[i];
    if (b - s.start < MIN_LEN || s.end - b < MIN_LEN) return { annot: a, sel: { kind: 'section', i } };
    out.sections.splice(i + 1, 0, { start: b, end: s.end, label });
    s.end = b;
  } else {
    const next = out.sections.filter((s) => s.start > b).reduce((m, s) => Math.min(m, s.start), Infinity);
    const e = Math.min(next, Math.max(end, b + 16));
    if (e - b < MIN_LEN) return { annot: a, sel: null };
    out.sections.push({ start: b, end: e, label });
  }
  out.sections = sorted(out.sections);
  return { annot: out, sel: { kind: 'section', i: out.sections.findIndex((s) => s.start === b) } };
}

/** "]": the section at `b` ends there (shorter); in a gap the section before it reaches up to `b` (longer). */
export function endAt(a: Annot, b: number): { annot: Annot; sel: Sel } {
  const out = clone(a);
  let i = sectionAt(out, b);
  if (i < 0) {
    // The last section that ends at or before b.
    i = out.sections.reduce((best, s, k) => (s.end <= b && (best < 0 || s.end > out.sections[best].end) ? k : best), -1);
    if (i < 0) return { annot: a, sel: null };
  }
  const s = out.sections[i];
  if (b - s.start < MIN_LEN) return { annot: a, sel: { kind: 'section', i } };
  s.end = b;
  return { annot: out, sel: { kind: 'section', i } };
}

export function addMarker(a: Annot, b: number, colour = MARKER_COLOURS[0]): { annot: Annot; sel: Sel } {
  const out = clone(a);
  const same = out.markers.findIndex((m) => m.beat === b);
  if (same >= 0) return { annot: a, sel: { kind: 'marker', i: same } };
  out.markers.push({ beat: b, label: '', colour });
  out.markers.sort((x, y) => x.beat - y.beat);
  return { annot: out, sel: { kind: 'marker', i: out.markers.findIndex((m) => m.beat === b) } };
}

/** A section with another label. A label change drops a kick setting that only fit the old label. */
function relabelled(s: LibrarySection, label: SectionLabel): LibrarySection {
  const r = { ...s, label };
  if ((s.kicks === false && label === 'break') || (s.kicks === true && label !== 'break')) delete r.kicks;
  return r;
}

export function relabel(a: Annot, i: number, label: SectionLabel): Annot {
  const out = clone(a);
  if (out.sections[i]) out.sections[i] = relabelled(out.sections[i], label);
  return out;
}

export function remove(a: Annot, sel: Sel): Annot {
  const out = clone(a);
  if (sel?.kind === 'section') out.sections.splice(sel.i, 1);
  if (sel?.kind === 'marker') out.markers.splice(sel.i, 1);
  return out;
}

export function setMarker(a: Annot, i: number, patch: Partial<LibraryMarker>): Annot {
  const out = clone(a);
  if (out.markers[i]) out.markers[i] = { ...out.markers[i], ...patch };
  return out;
}

/** Something that can be dragged: a section edge (both sides where two sections touch) or a marker. */
export type Grip =
  | { kind: 'edge'; left: number; right: number; beat: number } // section indices (−1: none)
  | { kind: 'marker'; i: number; beat: number };

/** Section edges, each once (a shared edge has both neighbours). */
export function edges(a: Annot): Grip[] {
  const out: Grip[] = [];
  a.sections.forEach((s, i) => {
    const prev = a.sections.findIndex((p) => p.end === s.start);
    out.push({ kind: 'edge', left: prev, right: i, beat: s.start });
    if (!a.sections.some((n) => n.start === s.end)) out.push({ kind: 'edge', left: i, right: -1, beat: s.end });
  });
  return out;
}

/** Moves a grip to beat `b`, kept inside its neighbours (sections stay at least MIN_LEN long and don't overlap). */
export function moveGrip(a: Annot, g: Grip, b: number): Annot {
  const out = clone(a);
  if (g.kind === 'marker') {
    if (out.markers[g.i]) out.markers[g.i].beat = b;
    return out;
  }
  const L = out.sections[g.left], R = out.sections[g.right];
  let lo = L ? L.start + MIN_LEN : -Infinity, hi = R ? R.end - MIN_LEN : Infinity;
  // Not into the next section over (a lone edge stops at its neighbour).
  if (!L) lo = Math.max(lo, ...out.sections.filter((s) => s.end <= R!.start).map((s) => s.end));
  if (!R) hi = Math.min(hi, ...out.sections.filter((s) => s.start >= L!.end).map((s) => s.start));
  const x = Math.min(hi, Math.max(lo, b));
  if (L) L.end = x;
  if (R) R.start = x;
  return out;
}

/** Marker indices stay valid while dragging; afterwards the markers are put back in order. */
export function tidy(a: Annot): Annot {
  const out = clone(a);
  out.markers.sort((x, y) => x.beat - y.beat);
  out.sections = sorted(out.sections);
  return out;
}

/** Title and artist of a deck track. An untagged file shows its file name ("Artist - Title.wav", no artist):
 *  then the extension goes and it splits at the first " - ", as `track-lib` matches it. Mix suffixes stay. */
export function deckNames(d: DeckState): { title: string; artist: string } {
  const m = d.artist.trim() ? null : /^(.+)\.([A-Za-z0-9]{1,4})$/.exec(d.title);
  if (!m) return { title: d.title.trim(), artist: d.artist.trim() };
  const i = m[1].indexOf(' - ');
  return i < 0 ? { title: m[1].trim(), artist: '' } : { title: m[1].slice(i + 3).trim(), artist: m[1].slice(0, i).trim() };
}

/** A new entry for a deck track that is not in the library (no audio: beats are the device's, moved by
 *  `offset`). StageLinQ tracks get their source, so they are found again by it; TCNet tracks by names. */
export function newEntry(d: DeckState, source: DeckSource, offset: number): LibraryEntry {
  const { title, artist } = deckNames(d);
  const sources: LibrarySource[] =
    source === 'stagelinq' && d.trackKey ? [{ kind: 'engine', uri: d.trackKey, beat_offset: offset }] : [];
  return {
    version: 1, id: uuid(), title, artist, duration_s: d.lengthS || 0, grid: null, sources,
    sections: [], markers: [], status: 'draft', notes: '',
  };
}

/** The entry with `annot` as its own sections and markers (ready for `library_save`). */
export function withAnnot(e: LibraryEntry, a: Annot): LibraryEntry {
  const { detected_sections: _, ...rest } = e;
  return { ...rest, sections: a.sections, markers: a.markers };
}
