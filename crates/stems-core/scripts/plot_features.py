"""Plots the CSV written by the analyse_wav example: stem levels, brightness and triggers over time.

    python crates/stems-core/scripts/plot_features.py track.stems.csv [--from 30] [--to 60] [--out plot.png]

Needs pandas and matplotlib (pip install pandas matplotlib).
"""
import argparse

import matplotlib.pyplot as plt
import pandas as pd

STEMS = ["kick", "snare", "hats", "bass", "melodic", "texture"]
TRIGGERS = ["kick", "snare", "hats"]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("csv")
    ap.add_argument("--from", dest="t0", type=float, default=None)
    ap.add_argument("--to", dest="t1", type=float, default=None)
    ap.add_argument("--out", default=None, help="write a PNG instead of opening a window")
    a = ap.parse_args()

    df = pd.read_csv(a.csv)
    if a.t0 is not None:
        df = df[df.time_s >= a.t0]
    if a.t1 is not None:
        df = df[df.time_s <= a.t1]

    rows = len(STEMS) + 1
    fig, axes = plt.subplots(rows, 1, sharex=True, figsize=(14, 1.4 * rows + 1))
    for ax, stem in zip(axes, STEMS):
        ax.fill_between(df.time_s, df[stem], step="mid", alpha=0.6)
        if stem in TRIGGERS:
            hits = df[df[f"{stem}_trig"].notna()]
            ax.vlines(hits.time_s, 0, hits[f"{stem}_trig"], colors="k", linewidth=0.8)
        ax.set_ylim(0, 1.05)
        ax.set_ylabel(stem, rotation=0, ha="right", va="center")
        ax.set_yticks([])
    axes[-1].plot(df.time_s, df.brightness)
    axes[-1].set_ylim(0, 1)
    axes[-1].set_ylabel("brightness", rotation=0, ha="right", va="center")
    axes[-1].set_xlabel("time (s)")
    fig.suptitle(f"{a.csv}: levels (filled) and triggers (black lines)")
    fig.tight_layout()
    if a.out:
        fig.savefig(a.out, dpi=110)
    else:
        plt.show()


if __name__ == "__main__":
    main()
