#!/bin/bash
# As the user u, in the same process, so that a signal gets there.
cd /home/u && exec setpriv --reuid u --regid u --init-groups env HOME=/home/u USER=u "$@"
