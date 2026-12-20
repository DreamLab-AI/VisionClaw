#!/usr/bin/env bash
# No builds or container operations. Render manifests and test with recorded calls.
set -euo pipefail
# The provider manifests live in the operator's Stratum extensions checkout.
# Without STRATUM_EXTENSIONS_DIR the manifest render is skipped and the launcher
# logic runs against a fixture directory.
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
if [[ -n ${STRATUM_EXTENSIONS_DIR:-} ]]; then
provider="$STRATUM_EXTENSIONS_DIR/providers/speech"
docker compose -p stratum-speech -f "$provider/compose.yaml" config --format json >"$tmp/base"
EXTERNAL_NETWORK=example_network ASR_CUDA_VISIBLE_DEVICES=GPU-example docker compose -p stratum-speech \
    -f "$provider/compose.yaml" -f "$provider/visionclaw.yaml" config --format json >"$tmp/shared"
python3 - "$tmp" "$provider" <<'PY'
import json, pathlib, sys
tmp, provider = map(pathlib.Path, sys.argv[1:])
for variant in ('base', 'shared'):
    config = json.loads((tmp / variant).read_text())
    assert config['name'] == 'stratum-speech'
    assert set(config['services']) == {'speech-to-text', 'pocket-tts'}
    assert all(v['name'].startswith('stratum-speech_') for v in config['volumes'].values())
    for service, name, port, directory in (
        ('speech-to-text', 'nemotron-asr', '8897', 'nemotron'),
        ('pocket-tts', 'pocket-tts', '8898', 'pocket'),
    ):
        engine = config['services'][service]
        assert engine['image'].startswith('stratum-')
        assert pathlib.Path(engine['build']['context']) == provider / directory
        assert len(engine['ports']) == 1
        published = engine['ports'][0]
        assert (published['host_ip'], str(published['published'])) == ('127.0.0.1', port)
        assert all(m['type'] == 'volume' for m in engine['volumes'])
        assert '/health' in str(engine['healthcheck']['test'])
        if variant == 'shared':
            assert config['networks']['visionclaw']['name'] == 'example_network'
            assert engine['container_name'] == name
        else:
            assert 'container_name' not in engine
            assert 'visionclaw' not in engine['networks']
    if variant == 'shared':
        devices = config['services']['speech-to-text']['deploy']['resources']['reservations']['devices']
        assert devices[0]['device_ids'] == ['GPU-example']
    assert 'deploy' not in config['services']['pocket-tts']
PY
else
    echo 'STRATUM_EXTENSIONS_DIR unset: provider manifest render skipped'
    mkdir -p "$tmp/extensions/providers/speech"
    export STRATUM_EXTENSIONS_DIR="$tmp/extensions"
    provider="$STRATUM_EXTENSIONS_DIR/providers/speech"
fi

# shellcheck source=../launch.sh
LAUNCH_SH_NO_MAIN=1 source "$root/scripts/launch.sh"
fixture_names=''
fixture_owner=''
docker() {
    printf '%s\n' "$*" >>"$tmp/calls"
    case "$1" in
        ps) printf '%s\n' "$fixture_names" ;;
        inspect) printf '%s\n' "$fixture_owner" ;;
        compose) return "${compose_status:-0}" ;;
        *) return 99 ;;
    esac
}

unset STRATUM_SPEECH
start_speech_engines
[[ ! -e "$tmp/calls" ]]
if STRATUM_SPEECH=unexpected start_speech_engines; then exit 1; fi
[[ ! -e "$tmp/calls" ]]

# A local selection without an extensions checkout fails before any Docker call.
for choice in tts asr both; do
    if (unset STRATUM_EXTENSIONS_DIR; STRATUM_SPEECH="$choice" start_speech_engines) 2>"$tmp/err"; then exit 1; fi
    grep -q STRATUM_EXTENSIONS_DIR "$tmp/err"
done
[[ ! -e "$tmp/calls" ]]

for choice in tts asr both; do
    case "$choice" in
        tts) expected='pocket-tts' ;;
        asr) expected='speech-to-text' ;;
        both) expected='pocket-tts speech-to-text' ;;
    esac
    STRATUM_SPEECH="$choice" start_speech_engines
    [[ "$(tail -1 "$tmp/calls")" == "compose -p stratum-speech -f $provider/compose.yaml -f $provider/visionclaw.yaml up -d --wait --no-recreate $expected" ]]
done

# The second engine is taken. Neither engine may be started.
: >"$tmp/calls"
fixture_names=nemotron-asr
for fixture_owner in 'another/speech-to-text' 'stratum-speech/unrelated' ''; do
    if STRATUM_SPEECH=both start_speech_engines; then exit 1; fi
done
if grep -q '^compose ' "$tmp/calls"; then exit 1; fi
fixture_owner='stratum-speech/speech-to-text'
STRATUM_SPEECH=asr start_speech_engines
if STRATUM_SPEECH=tts compose_status=1 start_speech_engines; then exit 1; fi
echo 'Speech provider manifests, selections, ownership and failure handling passed.'
