#!/usr/bin/env python3
"""Finish the demo GIF: trim the setup and paste in the rendered chart.

`demo.tape` records the command line with VHS and leaves the chart to
`demo-setup.sh`, which writes `demo-chart.png`. A terminal recorder cannot show
the Kitty, iTerm2 or Sixel escape sequences the CLI sends, so this script puts
the same bitmap below the prompt and writes the committed GIF.

Run it from the charton-cli/ directory after `vhs assets/demo.tape`:

    python assets/demo-gif.py
"""

from pathlib import Path

from PIL import Image

ASSETS = Path(__file__).resolve().parent
RAW = ASSETS / "nushell-demo.raw.gif"
CHART = ASSETS / "demo-chart.png"
OUT = ASSETS / "nushell-demo.gif"

# `demo.tape` clears the setup at 3.2 s and the command completes at 7.9 s,
# at 25 frames per second.
START_FRAME = 80
CHART_FRAME = 198

# The terminal leaves its block cursor on the blank line below the command;
# the band above the chart is painted black so the gap stays clean.
CURSOR_BAND_TOP = 43

# The chart is pasted just below the command line, centred in the 1024x640
# canvas. The background matches the terminal.
CHART_LEFT = 32
CHART_TOP = 52
BACKGROUND = (12, 12, 12, 255)


def main() -> None:
    recording = Image.open(RAW)
    chart = Image.open(CHART).convert("RGB")
    frames = []
    durations = []

    for index in range(recording.n_frames):
        recording.seek(index)
        if index < START_FRAME:
            continue
        frame = Image.alpha_composite(
            Image.new("RGBA", recording.size, BACKGROUND),
            recording.convert("RGBA"),
        ).convert("RGB")
        if index >= CHART_FRAME:
            frame.paste((0, 0, 0), (0, CURSOR_BAND_TOP, frame.width, CHART_TOP))
            frame.paste(chart, (CHART_LEFT, CHART_TOP))
        frames.append(frame)
        durations.append(recording.info.get("duration", 40))

    frames[0].save(
        OUT,
        save_all=True,
        append_images=frames[1:],
        duration=durations,
        loop=0,
        optimize=True,
        disposal=1,
        colors=64,
    )


if __name__ == "__main__":
    main()
