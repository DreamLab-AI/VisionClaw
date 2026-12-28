#!/usr/bin/env python3
"""ADR-2110 post-rebuild acceptance probes — runs INSIDE the VisionClaw dev container.

Invoked by `scripts/activation/adr-2110-check.sh` as
`docker exec -i <container> python3 - < adr-2110-check.py`, so every request goes
through the container's own nginx (:3001) and backend (:4000), and every secret
the probes need (VISIONCLAW_AGENT_KEY) stays in the container's environment: it
is read here and sent as a header, and is never printed or written to a receipt.

Each probe returns PASS or FAIL with evidence. Nothing here passes by finding
nothing: an empty trace, a missing KPI tile, an unreachable route or an absent
log line is a FAIL. The probes that need data seed their own, clearly labelled
fixtures and delete them afterwards:

  * trace   — three `kpi_agent_events` rows under a probe-only did:nostr, read
              back through GET /api/trace?agent=…; deleted before the KPI probe.
  * broker  — none: it uses a pending `high`/`critical`-tier case the inbox
              already serves, through the HTTP routes only, to collect
              refusals of unsigned recommendations (since 2026-12-21
              it no longer writes the case tables, whose only writer is the
              case state machine). A decision accepted instead is the failure.

The trace, the inbox and the case history need a power user. Set
ADR2110_PROBE_NOSTR_PRIVKEY to the 64-hex key of one and each request to them is
signed with NIP-98, by nostr-tools from the client's own node_modules. Without
it they are sent unsigned, which only the dev bypass (VISIONCLAW_DEV_MODE=1)
accepts. The key is passed to node on stdin and never printed.

Output: one JSON object on stdout. Diagnostics go to stderr.
"""

import hashlib
import json
import os
import re
import secrets
import sqlite3
import subprocess
import sys
import time
import urllib.error
import urllib.request

NGINX = "http://localhost:3001"
BACKEND = "http://localhost:4000"
APP_ROOT = "/app"
LOG_PATH = "/app/logs/rust.log"
RUST_BINARY = os.environ.get("RUST_BINARY", "/app/target/dev-runtime/visionclaw-server")
MIN_RATIONALE_CHARS = 20  # must equal enrichment_proposals_handler::MIN_RATIONALE_CHARS

RUN_ID = time.strftime("%Y%m%dT%H%M%SZ", time.gmtime()) + "-" + secrets.token_hex(3)
# 64-hex pubkey that cannot collide with a real identity in practice.
PROBE_PUBKEY = "ad2110" + secrets.token_hex(29)
PROBE_DID = f"did:nostr:{PROBE_PUBKEY}"


def data_dir():
    d = os.environ.get("DATA_DIR", "./data")
    return d if d.startswith("/") else os.path.normpath(os.path.join(APP_ROOT, d))


def encoded(body):
    """The bytes `body` is sent as, which are also the ones a signature names."""
    return json.dumps(body).encode() if body is not None else None


def http(method, url, body=None, headers=None, timeout=30):
    """Return (status, parsed-json-or-text). Never raises on HTTP status."""
    data = encoded(body)
    req = urllib.request.Request(url, data=data, method=method)
    req.add_header("Accept", "application/json")
    if data is not None:
        req.add_header("Content-Type", "application/json")
    for k, v in (headers or {}).items():
        req.add_header(k, v)
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            raw = r.read().decode("utf-8", "replace")
            status = r.status
    except urllib.error.HTTPError as e:
        raw = e.read().decode("utf-8", "replace")
        status = e.code
    except Exception as e:  # connection refused, timeout
        return None, f"{type(e).__name__}: {e}"
    try:
        return status, json.loads(raw)
    except ValueError:
        return status, raw[:500]


# Signs one NIP-98 event with the client's nostr-tools: {key, url, method, nonce} in, header out.
# The server takes each event id once, and the id covers only the URL, the method and the time in
# whole seconds, so a nonce tag keeps two requests to one URL in one second apart.
SIGN_JS = """
import { finalizeEvent } from 'nostr-tools/pure';
import { hexToBytes } from 'nostr-tools/utils';
import { getToken } from 'nostr-tools/nip98';
let input = '';
for await (const chunk of process.stdin) input += chunk;
const { key, url, method, more } = JSON.parse(input);
const secret = hexToBytes(key);
const sign = (event) => finalizeEvent({ ...event, tags: [...event.tags, ...more] }, secret);
process.stdout.write(await getToken(url, method, sign, true));
"""


def signed_http(method, url, body=None):
    """`http`, signed as the probe's power user when a key is configured."""
    key = os.environ.get("ADR2110_PROBE_NOSTR_PRIVKEY", "").strip()
    if not key:
        return http(method, url, body)
    more = [["nonce", secrets.token_hex(8)]]
    if body is not None:
        more.append(["payload", hashlib.sha256(encoded(body)).hexdigest()])
    try:
        signed = subprocess.run(
            ["node", "--input-type=module", "-e", SIGN_JS], cwd=os.path.join(APP_ROOT, "client"),
            input=json.dumps({"key": key, "url": url, "method": method,
                              "more": more}),
            capture_output=True, text=True, timeout=30)
    except (OSError, subprocess.TimeoutExpired) as e:
        return None, f"could not sign the request: {type(e).__name__}"
    if signed.returncode != 0 or not signed.stdout.startswith("Nostr "):
        # node's message may quote its input, so it is not repeated here.
        return None, "could not sign the request: nostr-tools refused the key or is not installed"
    return http(method, url, body, {"Authorization": signed.stdout})


UNSIGNED_NOTE = ("401/403: the dev bypass is off, so set ADR2110_PROBE_NOSTR_PRIVKEY to a power user's key")


def result(name, ok, evidence, notes=None):
    return {"probe": name, "verdict": "PASS" if ok else "FAIL", "evidence": evidence,
            "notes": notes or []}


# ---------------------------------------------------------------------------
# 0. The running binary is the source on disk
# ---------------------------------------------------------------------------

def probe_binding():
    ev = {"binary": RUST_BINARY}
    if not os.path.isfile(RUST_BINARY):
        return result("binding", False, ev, ["dev-runtime binary not found — has the wrapper built it?"])
    bin_mtime = os.path.getmtime(RUST_BINARY)
    ev["binary_mtime_utc"] = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(bin_mtime))
    newer = []
    for root in ("src", "crates"):
        for dirpath, _, files in os.walk(os.path.join(APP_ROOT, root)):
            if "/target" in dirpath:
                continue
            for f in files:
                if f.endswith((".rs", ".toml")):
                    p = os.path.join(dirpath, f)
                    if os.path.getmtime(p) > bin_mtime:
                        newer.append(p[len(APP_ROOT) + 1:])
    for f in ("Cargo.toml", "Cargo.lock", "build.rs"):
        p = os.path.join(APP_ROOT, f)
        if os.path.isfile(p) and os.path.getmtime(p) > bin_mtime:
            newer.append(f)
    ev["sources_newer_than_binary"] = sorted(newer)[:20]
    ev["sources_newer_count"] = len(newer)
    s_api, b_api = http("GET", f"{BACKEND}/api/health")
    s_ngx, _ = http("GET", f"{NGINX}/api/health")
    ev["backend_health_status"] = s_api
    ev["nginx_health_status"] = s_ngx
    ok = not newer and s_api == 200 and s_ngx == 200
    notes = []
    if newer:
        notes.append("binary is older than mounted source: the running server is NOT this tree")
    if s_api != 200 or s_ngx != 200:
        notes.append(f"health: backend={s_api} nginx={s_ngx} ({b_api if s_api != 200 else ''})")
    return result("binding", ok, ev, notes)


# ---------------------------------------------------------------------------
# 1. /api/trace — intent persisted verbatim and matched (FR5.1–5.2)
# ---------------------------------------------------------------------------

TRACE_SEEDS = [
    # (event_id offset, action, target, intent, expected intent_match)
    (1, "graph_update", "urn:kg:node-7", "op=graph_update target=urn:kg:node-7", True),
    # EXP-AC-005 auditor's counter-example: node-7 must not match node-70.
    (2, "graph_update", "urn:kg:node-70", "op=graph_update target=urn:kg:node-7", False),
    # No declaration: no intent and no intent_match on the wire (null ≠ false).
    (3, "graph_update", "urn:kg:node-7", None, None),
]


def probe_trace():
    db = os.path.join(data_dir(), "kpi.sqlite3")
    ev = {"db": db, "probe_agent": PROBE_DID}
    if not os.path.isfile(db):
        return result("trace_intent", False, ev, ["kpi.sqlite3 not found"])
    base_event = 9_200_000_000 + int(time.time()) % 100_000_000
    now_ms = int(time.time() * 1000)
    con = sqlite3.connect(db, timeout=10)
    try:
        cols = {r[1] for r in con.execute("PRAGMA table_info(kpi_agent_events)")}
        if "intent" not in cols:
            return result("trace_intent", False, ev, ["kpi_agent_events has no `intent` column"])
        ev["real_rows_with_intent_30d"] = con.execute(
            "SELECT COUNT(*) FROM kpi_agent_events WHERE intent IS NOT NULL AND observed_at_ms >= ? "
            "AND (agent_did IS NULL OR agent_did NOT LIKE 'did:nostr:ad2110%')",
            (now_ms - 30 * 86_400_000,)).fetchone()[0]
        for off, action, target, intent, _ in TRACE_SEEDS:
            con.execute(
                "INSERT INTO kpi_agent_events (event_id, source_agent_id, action_type, observed_at_ms, "
                "agent_did, action_type_name, source_urn, target_urn, intent) VALUES (?,?,?,?,?,?,?,?,?)",
                (base_event + off, 0, 0, now_ms - off, PROBE_DID, action,
                 f"urn:kg:adr2110-probe-{off}", target, intent))
        con.commit()
        status, body = signed_http("GET", f"{NGINX}/api/trace?agent={PROBE_DID}&window_ms=3600000")
        ev["http_status"] = status
        notes = [UNSIGNED_NOTE] if status in (401, 403) else []
        ok = status == 200 and isinstance(body, dict)
        if status is None:
            notes.append(str(body))
        records = [r for r in (body.get("records", []) if isinstance(body, dict) else [])
                   if r.get("agent_did") == PROBE_DID]
        ev["records_returned"] = len(records)
        if len(records) != len(TRACE_SEEDS):
            ok = False
            notes.append(f"expected {len(TRACE_SEEDS)} probe records, got {len(records)}")
        checks = []
        for off, action, target, intent, expect in TRACE_SEEDS:
            match = [r for r in records if r.get("intent") == intent
                     and (r.get("intent_match") if "intent_match" in r else None) == expect]
            # Absence must be absence: a None-intent record carries neither key.
            if intent is None:
                match = [r for r in records if "intent" not in r and "intent_match" not in r]
            got = bool(match)
            checks.append({"intent": intent, "target": target, "expected_intent_match": expect,
                           "observed": got})
            if not got:
                ok = False
                notes.append(f"seed {off}: no record with intent={intent!r} intent_match={expect!r}")
        ev["checks"] = checks
        return result("trace_intent", ok, ev, notes)
    finally:
        removed = con.execute("DELETE FROM kpi_agent_events WHERE agent_did = ?", (PROBE_DID,)).rowcount
        con.commit()
        con.close()
        ev["seed_rows_removed"] = removed


# ---------------------------------------------------------------------------
# 2. HITL Precision with its denominator (FR5.3–5.4)
# ---------------------------------------------------------------------------

def probe_hitl():
    status, body = http("GET", f"{NGINX}/api/kpi/summary", timeout=60)
    ev = {"http_status": status}
    if status != 200 or not isinstance(body, dict):
        return result("hitl_precision", False, ev, [f"GET /api/kpi/summary → {status}: {str(body)[:200]}"])
    data = body.get("data", body)
    ev["sha"] = data.get("sha")
    tiles = data.get("tiles", [])
    tile = next((t for t in tiles if t.get("kpi") == "hitl_precision"), None)
    if tile is None:
        return result("hitl_precision", False, ev, ["no hitl_precision tile"])
    ev["tile"] = {k: tile.get(k) for k in
                  ("status", "value", "numerator", "denominator", "sample_count", "snapshot_id", "source")}
    st, val, num, den = tile.get("status"), tile.get("value"), tile.get("numerator"), tile.get("denominator")
    notes = []
    ok = True
    if st == "awaiting_data_source":
        ok = False
        notes.append("HITL Precision is still the awaiting_data_source stub")
    elif den is None:
        ok = False
        notes.append("denominator not reported")
    elif st == "no_decided_cases":
        if val is not None or den != 0:
            ok = False
            notes.append("no_decided_cases must carry value=null and denominator=0")
        notes.append("no human-decided case in the window yet — the exit test still needs one")
    elif st == "computed":
        if not den or val is None or num is None or abs(val - num / den) > 1e-9:
            ok = False
            notes.append("computed value is not numerator ÷ denominator over a non-zero denominator")
    else:
        ok = False
        notes.append(f"unknown status {st!r}")
    return result("hitl_precision", ok, ev, notes)


# ---------------------------------------------------------------------------
# 3. Broker inbox + the server-side 422 rationale gate (FR2.2–2.4)
# ---------------------------------------------------------------------------

def probe_broker():
    """Read-only against the store: every request goes through the HTTP routes.

    Until 2026-12-21 this probe inserted a pending case into
    the live `enrichment.sqlite3` and deleted it (and any decision rows)
    afterwards, bypassing the case state machine, the only writer of those
    tables. It now uses a pending `high`/`critical`-tier case the inbox
    already serves. The attempts are UNSIGNED recommendations without a
    rationale: the gate must refuse each with 422 before anything is
    persisted, and even a broken gate could only record an unattributed
    recommendation, which moves no case. The case's history is read back
    through GET /api/broker/cases/{id}/history before and after to show
    nothing was recorded. With no such case the probe is not exercised (FAIL).
    """
    ev = {}
    notes = []
    s, inbox = signed_http("GET", f"{NGINX}/api/broker/inbox")
    ev["inbox_status"] = s
    if s != 200 or not isinstance(inbox, dict):
        return result("broker_rationale_gate", False, ev,
                      [f"GET /api/broker/inbox answered {s}. {UNSIGNED_NOTE}"])
    ev["inbox_total"] = inbox.get("total")
    case = next((c for c in inbox.get("cases", [])
                 if (c.get("metadata") or {}).get("risk_tier") in ("high", "critical")), None)
    if case is None:
        return result("broker_rationale_gate", False, ev,
                      ["not exercised: the inbox serves no pending high/critical-tier case. The probe no "
                       "longer seeds one into the live store (since 2026-12-21); open one through "
                       "the governed intake and run again"])
    case_id = case.get("id")
    ev["probe_case"] = case_id
    md = case.get("metadata", {})
    ev["inbox_case_metadata"] = {"risk_tier": md.get("risk_tier"), "confidence": md.get("confidence")}
    tier = md.get("risk_tier")

    def history():
        hs, hb = signed_http("GET", f"{NGINX}/api/broker/cases/{case_id}/history")
        if hs != 200 or not isinstance(hb, dict):
            return hs, None, None
        return hs, len(hb.get("decisions", [])), hb.get("status")

    hs, n_before, st_before = history()
    ev["history_before"] = {"status": hs, "decisions": n_before, "case_status": st_before}
    ok = hs == 200

    # Operator route: three refusals, each with the structured body.
    attempts = [("absent", None, 0), ("short", "too short", 9),
                ("whitespace-padded", "        x          ", 1)]
    refusals = []
    for label, reasoning, expect_chars in attempts:
        body = {"outcome": "approve"}
        if reasoning is not None:
            body["reasoning"] = reasoning
        s, rb = signed_http("POST", f"{NGINX}/api/broker/cases/{case_id}/decide", body)
        rec = {"route": "operator", "rationale": label, "status": s,
               "body": rb if isinstance(rb, dict) else str(rb)[:200]}
        good = (s == 422 and isinstance(rb, dict) and rb.get("code") == "rationale_required"
                and rb.get("tier") == tier and rb.get("min_chars") == MIN_RATIONALE_CHARS
                and rb.get("received_chars") == expect_chars and "reasoning" not in rb)
        rec["verdict"] = "PASS" if good else "FAIL"
        ok = ok and good
        refusals.append(rec)

    # Service route (agentbox bridge): same core, X-Agent-Key credential.
    key = os.environ.get("VISIONCLAW_AGENT_KEY", "")
    if key:
        s, rb = http("POST", f"{NGINX}/api/enrichment-proposals/{case_id}/decide",
                     {"outcome": "reject", "reasoning": "nope"}, {"X-Agent-Key": key})
        good = s == 422 and isinstance(rb, dict) and rb.get("code") == "rationale_required"
        refusals.append({"route": "service", "rationale": "short", "status": s,
                         "body": rb if isinstance(rb, dict) else str(rb)[:200],
                         "verdict": "PASS" if good else "FAIL"})
        ok = ok and good
    else:
        notes.append("service route not exercised: VISIONCLAW_AGENT_KEY unset in the container")
    ev["refusals"] = refusals

    # Refused means refused: nothing recorded, the case unmoved.
    hs, n_after, st_after = history()
    ev["history_after"] = {"status": hs, "decisions": n_after, "case_status": st_after}
    if hs != 200 or n_after != n_before or st_after != st_before:
        ok = False
        notes.append("a refused decision left state behind (read through the history route) — "
                     "the gate did not hold; the record stays for review, nothing is deleted")
    return result("broker_rationale_gate", ok, ev, notes)


# ---------------------------------------------------------------------------
# 4. ElevationActor boot reconciliation (FR4.5)
# ---------------------------------------------------------------------------

def probe_elevation():
    ev = {"log": LOG_PATH}
    if not os.path.isfile(LOG_PATH):
        return result("elevation_boot_reconciliation", False, ev, ["rust.log not found"])
    with open(LOG_PATH, "r", errors="replace") as f:
        lines = f.read().splitlines()
    starts = [i for i, l in enumerate(lines) if "Starting Rust backend" in l]
    seg = lines[starts[-1]:] if starts else lines
    ev["segment"] = "since last 'Starting Rust backend'" if starts else "whole log (no start marker)"
    pick = lambda pat: [l.strip()[:300] for l in seg if pat in l]
    started = pick("ElevationActor started")
    disabled = pick("ElevationActor disabled")
    connect_failed = pick("[Elevation] ACSP connect failed")
    recon = pick("[Elevation] boot reconciliation:")
    recon_err = pick("[Elevation] boot reconciliation read failed") + pick(
        "[Elevation] boot reconciliation failed"
    )
    ev.update({"started": started[-1:], "disabled": disabled[-1:], "connect_failed": connect_failed[-1:],
               "reconciliation": recon[-1:], "reconciliation_read_failed": recon_err[-1:]})
    notes = []
    m = re.search(r"(\d+) case\(s\) pending, (\d+) timed out", recon[-1]) if recon else None
    if m:
        ev["pending"], ev["timed_out"] = int(m.group(1)), int(m.group(2))
    ok = bool(started) and bool(m) and not recon_err
    if disabled:
        notes.append("ElevationActor disabled: needs FORUM_RELAY_URL + ACSP_PANEL_NOSTR_PRIVKEY")
    if connect_failed:
        notes.append("ACSP connect failed — reconciliation only runs after a live relay connection")
    if not recon:
        notes.append("no boot-reconciliation line since the last backend start")
    return result("elevation_boot_reconciliation", ok, ev, notes)


def main():
    probes = []
    for fn in (probe_binding, probe_trace, probe_hitl, probe_broker, probe_elevation):
        try:
            probes.append(fn())
        except Exception as e:  # a crashed probe is a failed probe
            probes.append(result(fn.__name__.replace("probe_", ""), False,
                                 {"exception": f"{type(e).__name__}: {e}"}))
    json.dump({"run_id": RUN_ID, "probes": probes}, sys.stdout, indent=2, default=str)


if __name__ == "__main__":
    main()
