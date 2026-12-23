#!/bin/sh
# The key goes with the package, and a repository without its key makes every
# `apt update` fail, so the repository goes too.
set -e
case "$1" in
    remove|purge) rm -f /etc/apt/sources.list.d/zebu.sources ;;
esac
exit 0
