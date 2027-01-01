"""M43 probe: can Resolume take a clip's or a layer's opacity ~30 times a second, by WebSocket and by OSC?

Usage (Resolume running, REST/WS on 127.0.0.1:8080, OSC in on 7000):
    python tools/resolume-probe/scripts/m43_opacity.py <layer> <clip> [--rate 30] [--seconds 2] [--scenes ws-clip,...]

<layer> and <clip> are 1-based (as OSC and REST). The clip must have content; it is connected for the scenes and the
layer is cleared afterwards if the clip was not playing before. Opacities go back to their values from before.

Per scene the opacity runs 1 -> 0 -> 1 (a cosine) over --seconds at --rate values a second. Watch the output while
it runs: smooth or steppy? The script then counts from the WebSocket log (docs/samples/m43-<scene>.jsonl):
values sent, parameter_update messages for the param, full composition pushes (and their bytes).

Scenes:
    ws-clip     WS set by id of clip.video.opacity
    ws-layer    WS set by id of layer.video.opacity
    osc-clip    OSC /composition/layers/L/clips/C/video/opacity f   (address under test, not in the notes yet)
    osc-layer   OSC /composition/layers/L/video/opacity f            (address under test, not in the notes yet)
    ws-clip-path  WS set by path /composition/layers/L/clips/C/video/opacity (the notes say by path fails for layers)
"""

import argparse
import json
import math
import os
import subprocess
import sys
import urllib.request
from collections import Counter

BASE = 'http://127.0.0.1:8080/api/v1'
ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..', '..'))
OUT = os.path.join(ROOT, 'docs', 'samples')
SCENES = ['ws-clip', 'ws-layer', 'osc-clip', 'osc-layer', 'ws-clip-path']


def composition():
    with urllib.request.urlopen(BASE + '/composition') as r:
        return json.load(r)


def curve(rate, seconds):
    n = max(2, round(rate * seconds))
    return [round(0.5 + 0.5 * math.cos(2 * math.pi * i / (n - 1)), 4) for i in range(n)]


def ws_set(param, value):
    return 'ws ' + json.dumps({'action': 'set', 'parameter': param, 'value': value})


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('layer', type=int)
    ap.add_argument('clip', type=int)
    ap.add_argument('--rate', type=float, default=30)
    ap.add_argument('--seconds', type=float, default=2)
    ap.add_argument('--scenes', default=','.join(SCENES))
    a = ap.parse_args()

    comp = composition()
    layer = comp['layers'][a.layer - 1]
    clip = layer['clips'][a.clip - 1]
    if clip['connected']['value'] == 'Empty' or not clip.get('video'):
        sys.exit(f'layer {a.layer} clip {a.clip} has no video content')
    lop, cop = layer['video']['opacity'], clip['video']['opacity']
    was_playing = clip['connected']['value'] in ('Connected', 'Connected & previewing')
    print(f"layer {a.layer} {layer['name']['value']!r} opacity id {lop['id']} = {lop['value']}")
    print(f"clip {a.clip} {clip['name']['value']!r} opacity id {cop['id']} = {cop['value']}, {clip['connected']['value']}")

    values = curve(a.rate, a.seconds)
    gap = round(1000 / a.rate)
    L, C = a.layer, a.clip
    by_id = lambda p: f"/parameter/by-id/{p['id']}"
    send = {
        'ws-clip': lambda v: ws_set(by_id(cop), v),
        'ws-layer': lambda v: ws_set(by_id(lop), v),
        'osc-clip': lambda v: f'osc /composition/layers/{L}/clips/{C}/video/opacity f:{v}',
        'osc-layer': lambda v: f'osc /composition/layers/{L}/video/opacity f:{v}',
        'ws-clip-path': lambda v: ws_set(f'/composition/layers/{L}/clips/{C}/video/opacity', v),
    }
    target = {'ws-clip': cop, 'ws-layer': lop, 'osc-clip': cop, 'osc-layer': lop, 'ws-clip-path': cop}
    restore = [ws_set(by_id(cop), cop['value']), ws_set(by_id(lop), lop['value'])]

    results = []
    for scene in a.scenes.split(','):
        steps = [f'sub {by_id(cop)}', f'sub {by_id(lop)}', *restore, 'wait 300',
                 f'osc /composition/layers/{L}/clips/{C}/connect i:1', 'wait 1500', f'mark {scene} start']
        for v in values:
            steps += [send[scene](v), f'wait {gap}']
        steps += [f'mark {scene} end', 'wait 1000', *restore]
        if not was_playing:
            steps += ['wait 200', f'osc /composition/layers/{L}/clear i:1', f'osc /composition/layers/{L}/clear i:0']
        log = f'm43-{scene}'
        print(f'\n=== {scene}: {len(values)} values at {a.rate:g}/s; watch the output ===')
        subprocess.run(['cargo', 'run', '-q', '-p', 'resolume-probe', '--', '--out', OUT, 'session', '--log', log,
                        '--tail-ms', '1500', *steps], cwd=ROOT, stdout=subprocess.DEVNULL, check=True)
        results.append(analyse(os.path.join(OUT, log + '.jsonl'), scene, target[scene]['id'], len(values)))

    print('\nscene          sent  updates  pushes  push KB  update gap ms (median / max)  errors')
    for r in results:
        print(f"{r['scene']:<14}{r['sent']:>5}{r['updates']:>9}{r['pushes']:>8}{r['push_kb']:>9}"
              f"{r['gap_med']:>14} / {r['gap_max']:<14}{r['errors']}")


def analyse(path, scene, param, sent):
    lines = [json.loads(l) for l in open(path, encoding='utf-8') if l.strip()]
    t0 = t1 = None
    for l in lines:
        if l.get('dir') == 'step' and str(l.get('step', '')).startswith('mark '):
            if l['step'].endswith(' start'):
                t0 = l['t_ms']
            elif l['step'].endswith(' end'):
                t1 = l['t_ms']
    # Count from the start mark to 500 ms after the end mark (pushes come ~85 ms late).
    inside = [l for l in lines if l.get('dir') == 'recv' and t0 is not None and t0 <= l['t_ms'] <= (t1 or t0) + 500]
    updates = [l['t_ms'] for l in inside
               if isinstance(l.get('msg'), dict) and l['msg'].get('type') == 'parameter_update' and l['msg'].get('id') == param]
    pushes = [l for l in inside if 'len' in l]
    errors = Counter(str(l['msg'].get('error')) for l in inside if isinstance(l.get('msg'), dict) and l['msg'].get('error'))
    gaps = sorted(b - a for a, b in zip(updates, updates[1:]))
    kinds = Counter(l.get('kind') for l in inside)
    print(f'  {scene}: received {dict(kinds)}')
    return {
        'scene': scene, 'sent': sent, 'updates': len(updates), 'pushes': len(pushes),
        'push_kb': round(sum(l['len'] for l in pushes) / 1024),
        'gap_med': round(gaps[len(gaps) // 2], 1) if gaps else '-', 'gap_max': round(gaps[-1], 1) if gaps else '-',
        'errors': dict(errors) or '',
    }


if __name__ == '__main__':
    main()
