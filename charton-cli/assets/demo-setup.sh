# Setup for the demo recording. `demo.tape` sources it before the visible
# command, so the prompt and the long title stay out of the typed line.
#
# The chart is written to a PNG instead of an inline image: a terminal recorder
# cannot capture the Kitty, iTerm2 or Sixel escape sequences, so the recording
# pastes the same bitmap into the frame. The command line is unchanged.
charton() {
    command charton "$@" --title 'charton - bubble scatter in your terminal' \
        --width 960 --height 540 --force -o assets/demo-chart.png
    sleep 30
}
export PS1='~ $ '
