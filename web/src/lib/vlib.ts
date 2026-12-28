// Video Library (SPEC §19): search, filters, folder tree and formatting for the Video Library tab. Pure.

import type { VlibClip, VlibFolder, VlibScan } from './types';

export type LengthFilter = 'any' | 'short' | 'medium' | 'long' | 'xlong';
export type ResFilter = 'any' | '4k' | '1080' | '720' | 'small' | 'portrait';
export type StatusFilter = 'any' | 'draft' | 'done' | 'untagged' | 'failed' | 'waiting';
export type SortBy = 'folder' | 'name' | 'length' | 'rating';

/** Where in the tree: every clip, a folder (and the folders inside it), or the missing clips. */
export type Place = { kind: 'all' } | { kind: 'folder'; root: number; dir: string } | { kind: 'missing' };

export interface Filters {
  /** Every word must be in the file name (case ignored). */
  text: string;
  place: Place;
  /** Tags the clip must have (all of them, or any of them with `any`). */
  must: string[];
  /** Tags it must not have. */
  not: string[];
  any: boolean;
  length: LengthFilter;
  res: ResFilter;
  /** `''` = any codec. */
  codec: string;
  alpha: 'any' | 'yes' | 'no';
  status: StatusFilter;
  /** At least this many stars. */
  rating: number;
}

export const NO_FILTERS: Filters = {
  text: '', place: { kind: 'all' }, must: [], not: [], any: false,
  length: 'any', res: 'any', codec: '', alpha: 'any', status: 'any', rating: 0,
};

export const LENGTHS: [LengthFilter, string][] = [
  ['any', 'Any length'], ['short', 'Under 10 s'], ['medium', '10–30 s'], ['long', '30 s – 2 min'], ['xlong', 'Over 2 min'],
];
export const RESOLUTIONS: [ResFilter, string][] = [
  ['any', 'Any size'], ['4k', '4K and up'], ['1080', '1080p'], ['720', '720p'], ['small', 'Smaller'], ['portrait', 'Portrait'],
];
export const STATUSES: [StatusFilter, string][] = [
  ['any', 'Any status'], ['draft', 'Draft'], ['done', 'Done'], ['untagged', 'Untagged'], ['failed', 'Failed'], ['waiting', 'Waiting'],
];
export const SORTS: [SortBy, string][] = [['folder', 'Folder'], ['name', 'Name'], ['length', 'Length'], ['rating', 'Rating']];

/** Lower-case words of a search text. */
export function words(text: string): string[] {
  return text.toLowerCase().split(/\s+/).filter(Boolean);
}

/** `clip` lies in `place`. */
export function inPlace(c: VlibClip, place: Place): boolean {
  if (place.kind === 'missing') return c.missing;
  if (c.missing) return false;
  if (place.kind === 'all') return true;
  return c.root === place.root && (place.dir === '' || c.dir === place.dir || c.dir.startsWith(place.dir + '/'));
}

function lengthOk(d: number | null, f: LengthFilter): boolean {
  if (f === 'any') return true;
  if (d == null) return false;
  return f === 'short' ? d < 10 : f === 'medium' ? d >= 10 && d < 30 : f === 'long' ? d >= 30 && d < 120 : d >= 120;
}

function resOk(c: VlibClip, f: ResFilter): boolean {
  if (f === 'any') return true;
  const w = c.width ?? 0, h = c.height ?? 0;
  if (!w || !h) return false;
  if (f === 'portrait') return h > w;
  const short = Math.min(w, h);
  return f === '4k' ? short >= 2000 : f === '1080' ? short >= 1000 && short < 2000 : f === '720' ? short >= 700 && short < 1000 : short < 700;
}

/** The clip passes every filter; `ws` = `words(f.text)` (computed once per search). */
export function matches(c: VlibClip, f: Filters, ws: string[]): boolean {
  if (!inPlace(c, f.place)) return false;
  if (ws.length) {
    const name = c.name.toLowerCase();
    if (!ws.every((w) => name.includes(w))) return false;
  }
  if (f.must.length) {
    const has = (t: string) => c.tags.includes(t);
    if (f.any ? !f.must.some(has) : !f.must.every(has)) return false;
  }
  if (f.not.some((t) => c.tags.includes(t))) return false;
  if (!lengthOk(c.duration, f.length) || !resOk(c, f.res)) return false;
  if (f.codec && c.codec !== f.codec) return false;
  if (f.alpha !== 'any' && c.alpha !== (f.alpha === 'yes')) return false;
  switch (f.status) {
    case 'draft': case 'done': if (c.status !== f.status) return false; break;
    case 'untagged': if (c.tags.length) return false; break;
    case 'failed': if (c.thumbs !== 2) return false; break;
    case 'waiting': if (c.thumbs !== 0) return false; break;
  }
  return c.rating >= f.rating;
}

const byName = (a: VlibClip, b: VlibClip) => a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: 'base' });

/** Sorted copy; `folder` keeps the server's order (folder, then name). */
export function sorted(clips: VlibClip[], by: SortBy): VlibClip[] {
  if (by === 'folder') return clips;
  const out = clips.slice();
  if (by === 'name') out.sort(byName);
  else if (by === 'length') out.sort((a, b) => (a.duration ?? Infinity) - (b.duration ?? Infinity) || byName(a, b));
  else out.sort((a, b) => b.rating - a.rating || byName(a, b));
  return out;
}

export interface TreeNode {
  root: number;
  /** Relative folder (`''` = the root). */
  dir: string;
  name: string;
  /** Clips in it and the folders inside it. */
  count: number;
  children: TreeNode[];
}

/** One tree per library folder, with the clip counts (missing clips not counted). */
export function buildTree(folders: VlibFolder[], clips: VlibClip[]): TreeNode[] {
  return folders.map((f) => {
    const top: TreeNode = { root: f.id, dir: '', name: f.path.split(/[\\/]/).filter(Boolean).pop() ?? f.path, count: 0, children: [] };
    const index = new Map<string, TreeNode>([['', top]]);
    const node = (dir: string): TreeNode => {
      let n = index.get(dir);
      if (n) return n;
      const cut = dir.lastIndexOf('/');
      const parent = node(cut < 0 ? '' : dir.slice(0, cut));
      n = { root: f.id, dir, name: dir.slice(cut + 1), count: 0, children: [] };
      parent.children.push(n);
      index.set(dir, n);
      return n;
    };
    for (const c of clips) {
      if (c.root !== f.id || c.missing) continue;
      let n: TreeNode | undefined = node(c.dir);
      // Count it in its folder and every folder above.
      for (let d = c.dir; ; ) {
        n = index.get(d);
        if (n) n.count++;
        if (d === '') break;
        const cut = d.lastIndexOf('/');
        d = cut < 0 ? '' : d.slice(0, cut);
      }
    }
    const sortTree = (n: TreeNode) => {
      n.children.sort((a, b) => a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: 'base' }));
      n.children.forEach(sortTree);
    };
    sortTree(top);
    return top;
  });
}

/** Every tag with the number of clips (not missing) that have it, by name. */
export function tagCounts(clips: VlibClip[]): [string, number][] {
  const m = new Map<string, number>();
  for (const c of clips) if (!c.missing) for (const t of c.tags) m.set(t, (m.get(t) ?? 0) + 1);
  return [...m].sort((a, b) => a[0].localeCompare(b[0]));
}

/** The codecs in use, by name. */
export function codecs(clips: VlibClip[]): string[] {
  return [...new Set(clips.map((c) => c.codec).filter((c): c is string => !!c))].sort();
}

/** Same rules as the server (`vlib::tags::normalise`), so the UI shows a tag as it will be stored. */
export function normaliseTag(raw: string): string | null {
  const lower = raw.trim().toLowerCase();
  const collapse = (s: string) => s.split(/\s+/).filter(Boolean).join(' ');
  const cut = lower.indexOf(':');
  let tag: string;
  if (cut >= 0) {
    const group = collapse(lower.slice(0, cut)), name = collapse(lower.slice(cut + 1));
    if (!name) return null;
    tag = group ? `${group}:${name}` : name;
  } else tag = collapse(lower);
  return tag ? [...tag].slice(0, 64).join('').trim() : null;
}

/** Tags typed into a box: separated by commas. */
export function parseTags(text: string): string[] {
  return [...new Set(text.split(',').map(normaliseTag).filter((t): t is string => !!t))];
}

export function fmtDuration(s: number | null): string {
  if (s == null) return '–';
  if (s < 60) return `${s < 10 ? s.toFixed(1) : Math.round(s)} s`;
  const m = Math.floor(s / 60), r = Math.round(s % 60);
  return `${m}:${String(r).padStart(2, '0')}`;
}

export function fmtSize(bytes: number): string {
  return bytes >= 1e9 ? `${(bytes / 1e9).toFixed(2)} GB` : `${(bytes / 1e6).toFixed(1)} MB`;
}

export function resLabel(c: VlibClip): string {
  return c.width && c.height ? `${c.width}×${c.height}` : '–';
}

/** Most screenshots per clip (`vlib::MAX_SHOTS`). */
export const MAX_SHOTS = 12;

/** The screenshot shown first: the middle one. */
export const middleShot = (c: VlibClip) => Math.ceil(c.shots / 2);

/** What a running scan is doing; `null` when none runs. */
export function scanProgress(s: VlibScan | undefined): string | null {
  if (!s?.running) return null;
  if (s.phase === 'walk') return 'Looking for clips…';
  if (s.phase === 'stopping') return 'Stopping after the clips being worked on…';
  return `Screenshots ${s.done} / ${s.total}`;
}

/** Screenshot `n` (1 to `c.shots`); `large`: the 960 px one. */
export function thumbUrl(c: VlibClip, n: number, large = false): string {
  return `/vlib/thumb/${c.id}/${n}.jpg?v=${c.v}${large ? '&size=960' : ''}`;
}
