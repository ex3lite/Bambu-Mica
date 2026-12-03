# Runs inside the isolated display after Prepare has loaded.
set -euo pipefail
dialog() {
  timeout 45 xdotool search --onlyvisible --sync --name "$1" | head -1
}
choose_path() {
  xdotool key ctrl+l
  sleep 0.3
  xdotool key ctrl+a
  xdotool type --clearmodifiers "$1"
  xdotool key Return
}
finish_save() {
  local pathname=$1
  for i in {1..100}; do test -s "$pathname" && break; sleep 1; done
  test -s "$pathname"
  sleep 3
  for i in {1..3}; do
    if ! wmctrl -l | grep -Eiq 'Save.*as'; then break; fi
    xdotool key Escape
    sleep 1
  done
}
client_frame() {
  import -window root /tmp/frame.png
  convert /tmp/frame.png -crop 1440x941+0+19 +repage "/out/$1.png"
}
trap 'import -window root /out/failed-state.png; wmctrl -l; tail /tmp/studio.log' ERR
# Direct STL launch uses an unsaved project titled "* Untitled".
# The project title can appear before the model is loaded. Wait for the enabled
# Slice plate action, then click Save with focus on the guest client.
ready=0
for ((i=0;i<100;i++)); do
  import -window root /tmp/prepare-ready.png
  ready=$(convert /tmp/prepare-ready.png -format '%[fx:p{1280,68}.g-p{1280,68}.r>0.45?1:0]' info:)
  if test "$ready" = 1; then break; fi
  sleep 1
done
test "$ready" = 1
wmctrl -ia "$wid"
xdotool mousemove 136 34
sleep 0.6
xdotool click 1
dialog '[Ss]ave' >/dev/null
choose_path "/out/$OUTPUT_STEM.3mf"
finish_save "/out/$OUTPUT_STEM.3mf"
# Set the view while still in Prepare, where these are camera shortcuts.
xdotool mousemove 840 620 click 1 key ctrl+0
sleep 2
xdotool key ctrl+1
sleep 2
xdotool mousemove 1240 68 click 1 mousemove 1430 949
echo 'Slice requested'
for i in {1..120}; do
  rendered=$(find /tmp/bamboo_model -type f -name '*.gcode' -size +30k -print -quit 2>/dev/null || true)
  if test -n "$rendered" && grep -q '^; EXECUTABLE_BLOCK_END' "$rendered"; then break; fi
  sleep 2
done
test -n "$rendered"
grep -q '^; EXECUTABLE_BLOCK_END' "$rendered"
cp "$rendered" "/out/$OUTPUT_STEM.gcode"
# Studio finishes the file before its Preview widget displays the trajectories.
# Wait for the vertical full-range slider and the dark Line Type legend.
ready=0
for i in {1..120}; do
  import -window root /tmp/scene.png
  ready=$(convert /tmp/scene.png -format '%[fx:(p{1406,500}.g-p{1406,500}.r>0.45 && p{1290,123}.r<0.5)?1:0]' info:)
  if test "$ready" = 1; then break; fi
  sleep 1
done
test "$ready" = 1
client_frame preview-fit
xdotool key ctrl+g
dialog '[Ee]xport|[Ss]ave' >/dev/null
choose_path "/out/$OUTPUT_STEM.gcode.3mf"
finish_save "/out/$OUTPUT_STEM.gcode.3mf"
echo 'Plate exported'
xdotool key Escape
sleep 1
xdotool key Escape
geom=$(xwininfo -id "$wid" | awk '/Absolute upper-left X/{x=$NF}/Absolute upper-left Y/{y=$NF}/Width:/{w=$NF}/Height:/{h=$NF}END{printf("%dx%d+%d+%d",w,h,x,y)}')
test "$geom" = '1440x941+0+19'
# Ctrl+G can also open the canvas Jump to Layer popup behind the native
# export dialog. Its Cancel button is widget-local and Escape may leave it up.
import -window root /tmp/after-export.png
if test "$(convert /tmp/after-export.png -format '%[fx:(p{815,470}.r>0.85 && p{1110,532}.r>0.85)?1:0]' info:)" = 1; then
  xdotool mousemove 1055 565
  sleep 0.6
  xdotool click 1
  sleep 1
fi
# The export notification fades. Collapse the settings sidebar to free up space for the cube and legend.
xdotool mousemove 525 106 click 1 mousemove 1428 948
sleep 9
# The different bed sizes need different wheel counts for comparable close-ups.
case "$SAMPLE_PRINTER" in
  p1s) steps=21 ;;
  a1-mini) steps=18 ;;
esac
xdotool mousemove 610 620 click --repeat "$steps" --delay 220 4
sleep 2
xdotool mousemove 620 700 mousedown 3
sleep 0.4
for x in 615 600 580 555 530 505 480 455 430 405 380 355 330; do
  xdotool mousemove "$x" 700
  sleep 0.12
done
xdotool mouseup 3 mousemove 1428 948
sleep 3
client_frame preview
# Let ImGui receive both pointer frames at the control before moving away.
legend_click() {
  local x=$1 y=$2
  xdotool mousemove "$x" "$y"
  sleep 0.6
  xdotool mousedown 1
  sleep 0.3
  xdotool mouseup 1
  sleep 0.6
}
wait_for_pixel() {
  local expression=$1
  for i in {1..30}; do
    import -window root /tmp/legend-state.png
    if test "$(convert /tmp/legend-state.png -format "%[fx:$expression]" info:)" = 1; then return; fi
    sleep 0.3
  done
  return 1
}
if [[ -n ${GRID_LAYER:-} ]]; then
  # Both profiles start with the higher thumb selected. Clamp it to layer
  # one, then advance to the requested layer using the normal Preview keys.
  xdotool mousemove 700 650 click 1
  xdotool key --repeat 21 --delay 120 shift+Down
  xdotool key --repeat "$((GRID_LAYER - 1))" --delay 200 Up
  xdotool mousemove 1428 948
  # At 1440 × 941, the upper (plus) grip is 9 px lower on the 100-layer
  # P1S cube than on the 67-layer A1 mini cube. Check its two edges at X=1397.
  case "$SAMPLE_PRINTER" in p1s) grip_top=796 ;; a1-mini) grip_top=787 ;; esac
  top="p{1397,$grip_top}" bottom="p{1397,$((grip_top+9))}"
  above="p{1397,$((grip_top-2))}" below="p{1397,$((grip_top+11))}"
  wait_for_pixel "$top.g-$top.r>0.42 && $bottom.g-$bottom.r>0.42 && $above.r>0.90 && $below.r>0.90"
  sleep 1
  client_frame grid-layer-4
  return
fi
if [[ "$SAMPLE_FILE" == cube20.stl && "$SAMPLE_PRINTER" == p1s ]]; then
  # The cube's Top surface checkbox (client 1241,268 + 19 px window decoration).
  legend_click 1241 287
  wait_for_pixel 'abs(p{1241,287}.g-p{1241,287}.r)<0.02'
  xdotool mousemove 1428 948
  sleep 1
  client_frame preview-top-hidden
  legend_click 1241 287
  wait_for_pixel 'p{1241,287}.g-p{1241,287}.r>0.4'
  # Color Scheme uses the same camera. Window decorations add 19 px to client Y.
  legend_click 1000 140
  xdotool mousemove 1428 948
  wait_for_pixel 'p{930,191}.g-p{930,191}.r>0.45'
  client_frame preview-scheme-menu
  legend_click 980 236
  xdotool mousemove 1428 948
  # The speed legend updates one frame before the combo fades out.
  wait_for_pixel 'p{804,191}.g-p{804,191}.r>0.8 && abs(p{930,191}.r-34/255)<0.005 && abs(p{930,191}.g-35/255)<0.005'
  sleep 1
  client_frame preview-speed
  legend_click 1000 140
  legend_click 980 169
  xdotool mousemove 1428 948
  wait_for_pixel 'p{1290,449}.r>0.23'
  client_frame preview-summary
  legend_click 1000 140
  legend_click 980 191
  xdotool mousemove 1428 948
  wait_for_pixel 'p{804,191}.r>0.95 && p{804,191}.b<0.4'
fi
legend_click 1294 107
xdotool mousemove 1428 948
wait_for_pixel 'p{1285,319}.r>0.22'
sleep 1
client_frame preview-folded
