#!/usr/bin/env bash
# Install apt packages on a CI runner, retrying the flaky mirror.
# apt-get update/install sometimes hang until `timeout` kills them (exit 124);
# a retry usually clears it, so a mirror hiccup no longer costs a CI round.
set -u
[ "$#" -gt 0 ] || { echo "usage: $0 PACKAGE..." >&2; exit 2; }
for attempt in 1 2 3; do
  if timeout 120 sudo apt-get update && \
     timeout 300 sudo apt-get install -y --no-install-recommends "$@"; then
    exit 0
  fi
  echo "apt attempt $attempt failed; retrying" >&2
  sleep $((attempt * 10))
done
echo "apt failed after 3 attempts" >&2
exit 1
