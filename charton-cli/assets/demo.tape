# Regenerate the demo GIF with VHS (https://github.com/charmbracelet/vhs).
#
# From the charton-cli/ directory, with the CLI built:
#     export PATH="$PWD/../target/debug:$PATH"
#     vhs assets/demo.tape
#     python assets/demo-gif.py
#
# `demo-gif.py` trims the setup and pastes in `demo-chart.png`, which
# `demo-setup.sh` renders with the same command. A terminal recorder cannot
# capture the Kitty, iTerm2 or Sixel escape sequences the CLI sends, so the
# recording shows the bitmap those protocols carry instead.

Output assets/nushell-demo.raw.gif

Set Shell "bash"
Set Width 1024
Set Height 640
Set FontSize 16
Set Padding 20
Set Theme "Builtin Dark"

# Wait for the shell, then set the prompt and the demo title without leaving
# setup text in the recording.
Sleep 2s
Set TypingSpeed 20ms
Type "source assets/demo-setup.sh"
Enter
Sleep 500ms
Type "clear"
Enter
Sleep 500ms

Set TypingSpeed 55ms
Type "charton point assets/demo.csv -x x -y y -c group --size size --theme dark"
Enter
Sleep 4s
