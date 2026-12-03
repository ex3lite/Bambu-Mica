# Bambu Mica development

Bambu Lab is the product focus. Use the selected printer and plate profile for dimensions, origin, exclusions and assets. Use P1S and a smaller Bambu Lab printer such as A1 mini for acceptance. Preserve existing behavior for other profiles as changes touch shared code.

## Screen-off development and testing

All local development, tests, troubleshooting and visual comparisons run silently and without presenting a window or taking focus on the owner's desktop, including at startup. This applies to subprocesses and retries.

- For the Mica UI, run `scripts/screenoff.sh frame.png --printer 'Studio:BBL/Bambu Lab P1S 0.4 nozzle' --fit-bed-first --view top --ortho --light`. It renders the actual app in an offscreen texture, with isolated settings. Fetch the pinned BBL catalog with `scripts/fetch-upstream.sh --profiles bambustudio` or set `MICA_BAMBU_STUDIO_PROFILES` to a Studio profiles directory. Use `--screenshot-3d` for scene-only diagnostics.
- For a reference binary that needs a display, run it in an isolated guest or container with a private virtual display and no audio devices, speakers, host display sockets, input forwarding or shared user configuration. Capture the guest framebuffer. Record the platform, release, viewport, projection and camera pose.
- Keep native file dialogs, screen recording, host screenshots and OS-level input automation off the owner's desktop. Test pointer and keyboard interactions through the in-memory client or the private guest display. If a method cannot guarantee isolation, use another method before launching.
