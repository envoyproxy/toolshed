#!/usr/bin/env bash

set -e -o pipefail

usermod -u "${USER_UID}" envoybuild &> /dev/null
chown envoybuild:envoybuild /home/envoybuild
if [[ -e /home/envoybuild/.cache ]]; then
    chown envoybuild:envoybuild /home/envoybuild/.cache
fi
if [[ -f /entrypoint-extra.sh ]]; then
    # shellcheck disable=SC1091
    . /entrypoint-extra.sh
fi

# Run the command as the build user, in place of this script, with the home
# directory of the user.
HOME="$(getent passwd envoybuild | cut -d: -f6)"
export HOME
exec setpriv --reuid=envoybuild --regid="$(id -g envoybuild)" --init-groups -- "$@"
