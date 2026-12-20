"""Synthetic 32-bar arrangement at 128 BPM to exercise the stem analyser (not real music).

    python crates/stems-core/scripts/make_demo.py            # writes demo.wav here (needs numpy, scipy)
    cargo run --release -p stems-core --example analyse_wav -- demo.wav demo.stems.csv
    python crates/stems-core/scripts/plot_features.py demo.stems.csv

Expected: kick on every beat except bars 17-24, hats on every off-beat except there, claps (snare) on 2 and 4 in
bars 25-32, bass from bar 9 (not in the breakdown), pad (melodic) in bars 17-24, riser (texture) in bars 21-24.
"""
import numpy as np
from scipy.io import wavfile
from scipy.signal import butter, sosfilt

SR, BPM = 48000, 128.0
beat = 60 / BPM
bars = 32
n = int(bars * 4 * beat * SR)
x = np.zeros(n)
rng = np.random.default_rng(1)
t_all = np.arange(n) / SR

def add(at, sig):
    i = int(at * SR)
    m = min(len(sig), n - i)
    if m > 0:
        x[i:i + m] += sig[:m]

def kick():
    t = np.arange(int(0.35 * SR)) / SR
    f = 50 + 110 * np.exp(-t / 0.03)
    return 0.9 * np.exp(-t / 0.13) * np.sin(2 * np.pi * np.cumsum(f) / SR)

def hat():
    t = np.arange(int(0.05 * SR)) / SR
    noise = sosfilt(butter(4, 7000, 'hp', fs=SR, output='sos'), rng.standard_normal(len(t)))
    return 0.25 * np.exp(-t / 0.012) * noise

def clap():
    t = np.arange(int(0.12 * SR)) / SR
    noise = sosfilt(butter(2, [900, 3500], 'bp', fs=SR, output='sos'), rng.standard_normal(len(t)))
    env = np.exp(-t / 0.035) * (1 + 0.6 * ((t > 0.01) & (t < 0.02)))
    return 0.8 * env * noise

# Sections (bars): 0-8 intro kick+hats, 8-16 + bass, 16-24 breakdown (pad, riser), 24-32 drop: all + claps + lead
for b in range(bars):
    for q in range(4):
        tb = (b * 4 + q) * beat
        if b < 16 or b >= 24:
            add(tb, kick())
        if b < 16 or b >= 24:
            add(tb + beat / 2, hat())
        if b >= 24 and q in (1, 3):
            add(tb, clap())
        if (8 <= b < 16 or b >= 24):
            # offbeat bass note, 1/8 long
            t = np.arange(int(beat / 2 * SR)) / SR
            f = 55.0 * (1.5 if (b % 2 and q == 3) else 1.0)
            add(tb + beat / 2, 0.35 * np.sin(2 * np.pi * f * t) * np.minimum(1, t / 0.005) * np.exp(-t / 0.25))

# Breakdown pad (bars 16-24): chord, slow swell; brightness rises via filter opening
s0, s1 = int(16 * 4 * beat * SR), int(24 * 4 * beat * SR)
t = np.arange(s1 - s0) / SR
pad = sum(np.sin(2 * np.pi * f * t) + 0.5 * np.sin(2 * np.pi * 2 * f * t) + 0.3 * np.sin(2 * np.pi * 4 * f * t) for f in (220, 277.2, 329.6))
x[s0:s1] += 0.08 * pad * np.minimum(1, t / 2)
# Riser: noise sweeping up over the last 4 bars of the breakdown
r0 = int(20 * 4 * beat * SR)
noise = rng.standard_normal(s1 - r0)
riser = sosfilt(butter(2, 3000, 'hp', fs=SR, output='sos'), noise) * np.linspace(0, 0.25, s1 - r0) ** 1.5
x[r0:s1] += riser
# Drop lead (bars 24-32): bright saw-ish stabs on 16ths
for b in range(24, 32):
    for k in range(16):
        if k % 3 == 0:
            tb = (b * 4 + k / 4) * beat
            tt = np.arange(int(beat / 4 * SR)) / SR
            f = 440.0
            saw = sum(np.sin(2 * np.pi * f * h * tt) / h for h in range(1, 12))
            add(tb, 0.06 * saw * np.exp(-tt / 0.08))

x /= np.max(np.abs(x)) * 1.05
wavfile.write("demo.wav", SR, (x * 32767).astype(np.int16))
print("bars: intro 1-8, +bass 9-16, breakdown 17-24 (pad, riser 21-24), drop 25-32 (+claps, lead)")
print(f"{n / SR:.1f} s; bar = {4 * beat:.3f} s")
