extends Node

## Agents' results in the forum that wait for the wearer (ADR-2262, decision 14). They stand
## in the same list as other cases and are decided on the same card, by presses only. The
## server says what the card shows, checked against the forum's board, and takes the decision
## there with the wearer's own signature.

const Decisions := preload("res://scripts/hud_decisions.gd")
const PREFIX: String = "result:"
const POLL_SEC: float = 30.0
const READ_ONLY: String = "This connection is not encrypted: others on the network may read this result, or change what you see. Decide on it in the forum."
## Where the server has no board, or does not know of results.
const IDLE_POLL_SEC: float = 300.0

var _hud: Node = null
var _decisions: Decisions = null
var _http: HTTPRequest = null
var _timer: Timer = null
var _base: String = ""
var _auth: RefCounted = null
# Whether the graph is connected. Without it the server may be gone, or be one whose certificate
# nobody has confirmed, and is not asked.
var _connected: bool = false
# Case id → the result as the server sent it.
var _results: Dictionary = {}


func setup(hud: Node, decisions: Decisions) -> void:
	_hud = hud
	_decisions = decisions
	_http = HTTPRequest.new()
	_http.timeout = 10.0
	add_child(_http)
	_http.request_completed.connect(func(result: int, code: int, _h: PackedStringArray, body: PackedByteArray) -> void:
		on_list(result == HTTPRequest.RESULT_SUCCESS, code, body.get_string_from_utf8()))
	_timer = Timer.new()
	_timer.one_shot = true
	_timer.timeout.connect(ask)
	add_child(_timer)


func configure(base: String, auth: RefCounted) -> void:
	if base == _base and auth == _auth:
		return
	_base = base
	_auth = auth
	_http.cancel_request()
	_results.clear()  # their cases go with the other server's (forget_all)
	_ask_soon_or_not()


func set_connected(on: bool) -> void:
	if on == _connected:
		return
	_connected = on
	_http.cancel_request()
	_ask_soon_or_not()


func _may_ask() -> bool:
	return _connected and _base != "" and _auth != null


func _ask_soon_or_not() -> void:
	if _may_ask():
		_timer.start(1.0)
	else:
		_timer.stop()


func ask() -> void:
	if not _may_ask():
		return
	var url := "%s/api/broker/results" % _base
	_http.cancel_request()
	var header: String = _auth.nip98_header(url, "GET", "")
	if _http.request(url, PackedStringArray(["Authorization: %s" % header])) != OK:
		_timer.start(POLL_SEC)


## The server's list. A list that could not be read changes nothing.
func on_list(arrived: bool, code: int, text: String) -> void:
	var parsed: Variant = JSON.parse_string(text) if arrived and code == 200 else null
	var here: bool = parsed is Dictionary and bool(parsed.get("set_up", false))
	_timer.start(POLL_SEC if here or not arrived or code >= 500 else IDLE_POLL_SEC)
	if not parsed is Dictionary or parsed.get("code", "") == "forum_unreachable":
		return
	var now: Dictionary = {}
	for r: Variant in parsed.get("results", []):
		if r is Dictionary and str(r.get("request", "")) != "":
			now[PREFIX + str(r["request"])] = r
	for id: String in _results.keys():
		if not now.has(id) and not _decisions.is_deciding(id):
			_results.erase(id)
			_hud.forget_case(id)
	for id: String in now:
		_results[id] = now[id]
		if _decisions.cases.get(id) != heading(id):
			_hud.list_case(id, heading(id))


func has(case_id: String) -> bool:
	return _results.has(case_id)


func heading(case_id: String) -> String:
	return "%s: %s" % [_text(case_id, "from"), _text(case_id, "title")]


func title(case_id: String) -> String:
	return "A result from %s waits for you" % _text(case_id, "from")


## All that is approved, or the beginning of what is too long for the card. An approval is for
## what was read, so that one is not approved here.
func body(case_id: String) -> String:
	var name: String = _text(case_id, "title")
	var text: String = _text(case_id, "text")
	# A spoken task's title is how its text begins.
	if text != "" and not text.begins_with(name.trim_suffix("…")):
		text = "%s\n%s" % [name, text]
	elif text == "":
		text = name
	var whole: String = "%s\nGoes to: %s\nResult: %s\nRun: %s" % [text, _text(case_id, "column"), _text(case_id, "result"), _text(case_id, "run")]
	if _decisions.fits(whole):
		return whole
	return "%s\n%s…\n\nToo long to read here. Approve it in the forum." % [
			_text(case_id, "title").left(150), _text(case_id, "text").left(300).replace("\n", " ")]


## Without encryption somebody between could show another result than the one that is signed
## for, so none is decided on.
func encrypted() -> bool:
	return _base.to_lower().begins_with("https://")


func can_be_read(case_id: String) -> bool:
	return not body(case_id).ends_with("Approve it in the forum.")


## What an approval of the result on the card has to repeat.
func shown(case_id: String) -> String:
	return _text(case_id, "shown")


## The decision that is signed already and that the forum has not taken, or {}.
func signed(case_id: String) -> Dictionary:
	var s: Variant = _results.get(case_id, {}).get("signed")
	return s if s is Dictionary else {}


func url(case_id: String) -> String:
	return "%s/api/broker/results/%s/signer-decisions" % [_base, case_id.trim_prefix(PREFIX)]


func _text(case_id: String, key: String) -> String:
	return str(_results.get(case_id, {}).get(key, ""))
