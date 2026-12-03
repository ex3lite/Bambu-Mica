#!/usr/bin/env bash
# Apple Silicon + Docker. The optional STL is used in slice mode.
set -euo pipefail
if (( $# < 2 || $# > 5 )); then
  echo "Usage: $0 release.AppImage new-output-directory [p1s|a1-mini] [prepare|empty-slice|slice [model.stl]]" >&2
  exit 2
fi
case ${3:-p1s} in
  p1s) seed=BambuStudio.conf ;;
  a1-mini) seed=A1-mini.conf ;;
  *) echo "Unknown printer: $3" >&2; exit 2 ;;
esac
srcdir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
mode=${4:-prepare}
case $mode in
  prepare|empty-slice)
    test "$#" -lt 5 || { echo 'A model requires slice mode' >&2; exit 2; }
    extra_mounts=()
    ;;
  slice)
    model=${5:-$srcdir/../../models/cube20.stl}
    test -f "$model" && [[ "$model" == *.stl ]] || { echo "Expected an STL file: $model" >&2; exit 2; }
    model=$(cd "$(dirname "$model")" && pwd)/$(basename "$model")
    filename=$(basename "$model")
    if [[ -n ${STUDIO_GRID_LAYER:-} && ( $filename != cube20.stl || ${STUDIO_GRID_LAYER} != 4 ) ]]; then
      echo 'Grid reference uses layer 4 of cube20.stl' >&2
      exit 2
    fi
    stem=${filename%.stl}
    if test "$filename" = cube20.stl; then stem=cube; fi
    extra_mounts=(--mount "type=bind,source=$model,target=/input/$filename,readonly"
      --env "SAMPLE_FILE=$filename" --env "OUTPUT_STEM=$stem" --env "GRID_LAYER=${STUDIO_GRID_LAYER:-}"
      --mount "type=bind,source=$srcdir/capture-slice.sh,target=/capture-slice.sh,readonly")
    ;;
  *) echo "Unknown capture mode: $mode" >&2; exit 2 ;;
esac
asset=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
digest=01a9d25179df6495ecb3d402628232b31a10cff1f8991f052988383adf680eea
if command -v shasum >/dev/null; then actual=$(shasum -a 256 "$asset"); else actual=$(sha256sum "$asset"); fi
test "${actual%% *}" = "$digest" || { echo 'Wrong release SHA-256' >&2; exit 1; }
mkdir "$2"
out=$(cd "$2" && pwd)
chmod 0770 "$out"
tag=${STUDIO_CAPTURE_IMAGE:-bambu-reference-02-09-02-62:local}
if test -z "${STUDIO_CAPTURE_IMAGE:-}"; then
  docker build --platform linux/arm64 -t "$tag" "$srcdir"
fi
docker run --rm -i --platform linux/arm64 --group-add "$(id -g)" --network none --cap-drop ALL \
  --security-opt no-new-privileges --shm-size=1g \
  --mount "type=bind,source=$asset,target=/release.AppImage,readonly" \
  --mount "type=bind,source=$srcdir/$seed,target=/seed.json,readonly" \
  --env "CAPTURE_MODE=$mode" --env "SAMPLE_PRINTER=${3:-p1s}" ${extra_mounts[@]+"${extra_mounts[@]}"} \
  --mount "type=bind,source=$out,target=/out" "$tag" bash -se <<'GUEST'
export DISPLAY=:98
export XDG_RUNTIME_DIR=/tmp/studio-runtime
mkdir -p "$XDG_RUNTIME_DIR" "$HOME/.config/BambuStudio"
chmod 0700 "$XDG_RUNTIME_DIR"
if test "$CAPTURE_MODE" = slice; then
  # The vendor default is Filament; its persisted option 1 selects Line Type.
  sed '/"app": {/a\    "enable_record_gcodeviewer_option_item": true, "gcodeviewer_option_item": "1", "zoom_to_mouse": false,' /seed.json > "$HOME/.config/BambuStudio/BambuStudio.conf"
else
  cp /seed.json "$HOME/.config/BambuStudio/BambuStudio.conf"
fi
unsquashfs -processors 4 -o 944632 -d app /release.AppImage >/tmp/extract.log
Xvfb :98 -screen 0 1440x960x24 -dpi 96 -ac -nolisten tcp +extension GLX >/tmp/xvfb.log 2>&1 &
for i in {1..30}; do xdpyinfo >/dev/null 2>&1 && break; sleep 1; done
eval "$(dbus-launch --sh-syntax)"
openbox >/tmp/openbox.log 2>&1 &
arguments=()
title='^Untitled$'
if test "$CAPTURE_MODE" = slice; then
  arguments=("/input/$SAMPLE_FILE")
  title='^[*] Untitled$'
fi
qemu-x86_64-static -E LD_LIBRARY_PATH="$HOME/app/bin" "$HOME/app/bin/bambu-studio" \
  --datadir "$HOME/.config/BambuStudio" "${arguments[@]}" >/tmp/studio.log 2>&1 &
studio_pid=$!
# Wait for the managed client. Transient GTK windows can vanish during xdotool's tree walk.
wid=
for ((i=0;i<240;i++)); do
  kill -0 "$studio_pid" || { cat /tmp/studio.log >&2; exit 1; }
  wid=$(wmctrl -l 2>/dev/null | awk -v pattern="$title" '{ id=$1; sub(/^[^ ]+ +[^ ]+ +[^ ]+ +/, ""); if ($0 ~ pattern) print id }') || wid=
  if [[ -n "$wid" ]] && wmctrl -ir "$wid" -b add,maximized_vert,maximized_horz; then break; fi
  wid=
  sleep 1
done
test -n "$wid"
for i in {1..30}; do
  xwininfo -id "$wid" | grep -q 'Width: 1440' && break
  sleep 1
done
# Top-left Prepare tab at 96 dpi. Allow a cold-start WebKit homepage to settle first.
sleep 3
if test "$CAPTURE_MODE" = slice; then
  source /capture-slice.sh
  exit
fi
xdotool mousemove 129 68 click 1 mousemove 1428 954
# Require multiple state-specific pixels before recording. This prevents a blank or stale framebuffer.
capture_state() {
  local name=$1 want_top=$2 phase reference timeout=120
  for ((i=0;i<timeout;i++)); do
    kill -0 "$studio_pid" || { cat /tmp/studio.log >&2; return 1; }
    import -window root /tmp/frame.png
    phase=$(convert /tmp/frame.png -format '%[fx:round(255*p{850,310}.r)]' info:)
    reference=$(convert /tmp/frame.png -format '%[fx:round(255*p{810,420}.r)]' info:)
    if ((reference >= 55 && reference <= 85)) &&
       { ((want_top == 1 && phase >= 55 && phase <= 85)) || ((want_top == 0 && phase == 231)); }; then
      sleep 1
      import -window root "/out/$name.png"
      geom=$(xwininfo -id "$wid" | awk '/Absolute upper-left X/{x=$NF}/Absolute upper-left Y/{y=$NF}/Width:/{w=$NF}/Height:/{h=$NF}END{printf("%dx%d+%d+%d",w,h,x,y)}')
      test "$geom" = '1440x941+0+19' || { echo "Unexpected client geometry $geom" >&2; return 1; }
      convert "/out/$name.png" -crop "$geom" +repage "/out/$name-client.png"
      return 0
    fi
    sleep 1
  done
  cp /tmp/frame.png "/out/timeout-$name.png"
  echo "Timed out waiting for $name" >&2
  cat /tmp/studio.log >&2
  return 1
}
sleep 3
xdotool key ctrl+0
sleep 2
xdotool key ctrl+1
capture_state prepare-top 1
if test "$CAPTURE_MODE" = empty-slice; then
  # Drive the normal button on an empty plate; record both the transition and return.
  for action in slice return; do
    if test "$action" = slice; then x=1240; else x=129; fi
    xdotool mousemove "$x" 68 click 1 mousemove 1428 948
    # The tab switches before GTK repaints its 3D canvas. Wait for both the tab and
    # the empty plate thumbnail, then for it to disappear on returning to Prepare.
    if test "$action" = slice; then
      ready='p{260,59}.g-p{260,59}.r>0.5 && abs(p{560,179}.r-151/255)<0.02'
    else
      ready='p{80,59}.g-p{80,59}.r>0.5 && abs(p{560,179}.r-231/255)<0.02'
    fi
    seen=0
    for i in {1..120}; do
      import -window root /tmp/empty.png
      seen=$(convert /tmp/empty.png -format "%[fx:($ready)?1:0]" info:)
      if test "$seen" = 1; then break; fi
      sleep 1
    done
    test "$seen" = 1
    convert /tmp/empty.png -crop 1440x941+0+19 +repage "/out/after-$action.png"
    if test "$action" = slice; then
      # Studio's default non-FXAA canvas draws to the window back buffer. Preserve
      # the GLX window visuals so its available sample buffers can be checked.
      glxinfo -t | sed -n '/GLX Visuals/,/GLXFBConfigs/{ /GLXFBConfigs/!p; }' > /out/preview-glx-visuals.txt
    fi
  done
  exit
fi
xdotool key ctrl+0
capture_state prepare-topfront 0
xdotool key ctrl+1
capture_state prepare-top-repeat 1
grep -E '"(curr_bed_type|language|use_perspective_camera|user_mode|nozzle_diameter|machine|process)"[[:space:]]*:' "$HOME/.config/BambuStudio/BambuStudio.conf" > /out/preset-selection.txt
xwininfo -id "$wid" > /out/client-x11.txt
xwininfo -root -tree > /out/x11-tree.txt
GUEST
if test "$mode" = slice; then
  python3 "$srcdir/extract-slice.py" "$out" "$model"
fi
