#!/bin/sh
# Adds the Zebu package repository, so that the app updates with the system.
# Only when there is no such file: a repository someone switched off
# ("Enabled: no", which is also what an Ubuntu release upgrade does) stays off.
set -e
list=/etc/apt/sources.list.d/zebu.sources
if [ "$1" = configure ] && [ ! -e "$list" ] && [ -d /etc/apt/sources.list.d ]; then
    cat > "$list" <<'EOF'
# Added by the zebu package, removed with it. "Enabled: no" switches it off.
Types: deb
URIs: https://app-downloads.zebu.work/desktop
Suites: stable
Components: main
Architectures: amd64
Signed-By: /usr/share/keyrings/zebu-packages.asc
EOF
    chmod 644 "$list"
fi
exit 0
