#!/bin/bash
# Runs SDRplay's service and cqusdr-soapy together in one container, and ends both when either
# ends, so that Docker starts both again. cqusdr-soapy ends first, to let go of the radio
# while the service is still there.
set -u
# What a killed service leaves here keeps the next from starting. The container has its own.
rm -rf /dev/shm/*
sdrplay_apiService &
service=$!
program=
asked=
# It takes the signal itself, and this script goes on below.
trap '[ -z "$program" ] || kill -TERM "$program" 2>/dev/null; asked=yes' TERM INT
sleep 2
if [ -z "$asked" ]; then
    cqusdr-soapy "$@" &
    program=$!
    # In case the signal came just before it could be passed on.
    [ -z "$asked" ] || kill -TERM "$program"
    wait -n "$service" "$program"
    status=$?
    if [ -z "$asked" ] && kill -0 "$program" 2>/dev/null; then
        echo "SDRplay's service ended with $status. Ending, so that both can be started again." >&2
        kill -TERM "$program"
        status=6
    fi
    # Once more, because the signal ended the first wait.
    last=0
    while kill -0 "$program" 2>/dev/null; do wait "$program"; last=$?; done
    [ -z "$asked" ] || status=$last
fi
kill -TERM "$service" 2>/dev/null
wait "$service" 2>/dev/null
exit "${status:-0}"
