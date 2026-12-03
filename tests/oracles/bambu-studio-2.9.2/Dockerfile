FROM debian:trixie-slim AS emulator
RUN apt-get update && apt-get install -y --no-install-recommends qemu-user && /usr/bin/qemu-x86_64 --version
FROM ubuntu:24.04
ENV DEBIAN_FRONTEND=noninteractive
RUN dpkg --add-architecture amd64 && sed -i '/^Types: deb/a Architectures: arm64' /etc/apt/sources.list.d/ubuntu.sources && printf '%s\n' 'deb [arch=amd64] http://archive.ubuntu.com/ubuntu noble main universe' 'deb [arch=amd64] http://archive.ubuntu.com/ubuntu noble-updates main universe' 'deb [arch=amd64] http://security.ubuntu.com/ubuntu noble-security main universe' > /etc/apt/sources.list.d/amd64.list
RUN apt-get update && apt-get install -y --no-install-recommends qemu-user-static squashfs-tools xvfb xauth xdotool x11-utils imagemagick openbox wmctrl mesa-utils dbus-x11 fonts-dejavu-core fonts-liberation ca-certificates libgl1:amd64 libgl1-mesa-dri:amd64 libglx-mesa0:amd64 libegl1:amd64 libglu1-mesa:amd64 libglew2.2:amd64 libwebkit2gtk-4.1-0:amd64 libgtk-3-0t64:amd64 libsecret-1-0:amd64 libgstreamer1.0-0:amd64 gstreamer1.0-plugins-base:amd64 libnss3:amd64 libcurl4t64:amd64 libosmesa6:amd64 libxss1:amd64 libgstreamer-plugins-bad1.0-0:amd64 && apt-get clean
RUN useradd --create-home --uid 2000 studio
ENV LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe WEBKIT_DISABLE_COMPOSITING_MODE=1 GDK_BACKEND=x11 GTK_THEME=Adwaita:light SDL_AUDIODRIVER=dummy PULSE_SERVER=unix:/tmp/oracle-no-audio LANG=C.UTF-8
USER studio
WORKDIR /home/studio

USER root
RUN apt-get update && apt-get install -y --no-install-recommends locales && sed -i -e '/^# en_US.UTF-8/s/^# //' -e '/^# en_GB.UTF-8/s/^# //' /etc/locale.gen && locale-gen
RUN for bin in /usr/lib/x86_64-linux-gnu/webkit2gtk-4.1/WebKit*Process /usr/lib/x86_64-linux-gnu/gstreamer1.0/gstreamer-1.0/gst-plugin-scanner; do if test -f "$bin"; then mv "$bin" "$bin.x86"; printf '#!/bin/sh\nexec /usr/bin/qemu-x86_64-static "%s.x86" "$@"\n' "$bin" > "$bin"; chmod 755 "$bin"; fi; done
COPY --from=emulator /usr/bin/qemu-x86_64 /usr/bin/qemu-x86_64-static
USER studio
ENV SSL_CERT_FILE=/etc/ssl/certs/ca-certificates.crt WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1 JSC_useJIT=false LC_ALL=en_US.UTF-8 LANG=en_US.UTF-8
