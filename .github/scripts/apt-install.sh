#!/usr/bin/env bash
# Installs apt packages, restarting a download that hangs on a dead mirror.
set -u
for attempt in 1 2 3; do
  sudo timeout 60 apt-get -o Acquire::Retries=3 update &&
    sudo timeout 240 apt-get -o Acquire::Retries=3 install -y --no-install-recommends "$@" &&
    exit 0
  echo "apt attempt $attempt failed" >&2
  sudo dpkg --configure -a
done
exit 1
