extends Node

## The card that asks for the wearer's decision, and the request that carries it (ADR-2263).
## The headset holds only a device key, never the human's: the server asks the human's own
## remote signer (NIP-46, paired from the web control centre) to sign the kind-31403, the human
## approves it there, and only that signed event is attributed and applied.

const XRTheme := preload("res://scripts/xr_theme.gd")
const BackendCaps := preload("res://scripts/backend_caps.gd")
const Keyboard := preload("res://scripts/hud_keyboard.gd")
const Results := preload("res://scripts/hud_results.gd")
const HINT_META: StringName = &"hint"
const BTN_H: int = 64
const HEADSET_DECISION_NOTICE: String = "Decisions made here are signed by your own signer: approve each one there. Your key never reaches this headset."
const SIGNED_NOTICE: String = "You have signed this already, but the forum has not taken it yet. Press %s to send the same again."
## Seconds between polls of a decision awaiting the human's signer.
const SIGNER_POLL_SECONDS: float = 2.0
# Hard cap on a single decide POST. A stalled request fires request_completed with
# RESULT_TIMEOUT at this point, releasing the single-in-flight decision gate.
const DECIDE_TIMEOUT_SEC: float = 10.0
## Approve and Deny ask for a second press, because a button fires the moment the trigger is
## pulled (ADR-2033) and a slipped ray cannot slide off to cancel. The second press counts from
## CONFIRM_MIN_GAP_MS (sooner is one trigger bouncing) until CONFIRM_SECONDS after the first. A
## press sooner than that starts the wait again, so no run of quick presses adds up. Longer than
## a double-click may take (graph_scene.gd DOUBLE_CLICK_SEC).
const CONFIRM_MIN_GAP_MS: int = 600
const CONFIRM_SECONDS: float = 6.0
## The card can open under a ray that is busy with something else: a key, a button, a double-click.
const CARD_SETTLE_MS: int = 800

## Why no decision may be made just now, or "". GraphScene knows what the wearer can see.
var blocked: Callable = Callable()
## Every case that waits: case id → what is asked. A card put off with Later stays in it.
var cases: Dictionary = {}
## The cases among them that are agents' results in the forum.
var results: Results = null

var _hud: Node = null
var _panel: PanelContainer = null
var _title: Label = null
var _summary: Label = null
var _notice: Label = null
var _approve: Button = null
var _deny: Button = null
var _later: Button = null
var _caps: Dictionary = {}
var _http_base: String = ""
var _nostr_auth: RefCounted = null  # Rust NostrAuth
var _decide_http: HTTPRequest = null
var _pair_code_http: HTTPRequest = null
var _current_case_id: String = ""
# What the open card shows of a result: an approval names it.
var _shown: String = ""
# What the card says when there is no news.
var _resting_notice: String = HEADSET_DECISION_NOTICE
var _last_outcome: String = ""
# Case id captured at POST time: show_case() can swap _current_case_id between the request and
# its response, and the verdict belongs to the case that was sent.
var _pending_case_id: String = ""
# The server's id for a decision awaiting the human's signer.
var _signer_request_id: String = ""
# The human's own reasoning for the next decision.
var _decision_reasoning: String = ""
# The outcome whose button was pressed once and waits for its second press.
var _confirm_outcome: String = ""
var _confirm_armed_ms: int = 0
var _confirm_timer: Timer = null
var _card_shown_ms: int = 0
var _may_decide: bool = true
var _reasoning_label: Label = null
var _reasoning_type_button: Button = null
var _keyboard: Keyboard = null
var _panel_anchor_top: float = 0.0   # the card's resting top, restored when typing ends
# The card's place on the panel, as the scene has it, and the one with room for a result.
var _small: Rect2 = Rect2()
const LARGE: Rect2 = Rect2(0.02, 0.02, 0.96, 0.96)
# What the large card holds besides the text: a title, two lines of notice, one of reasoning, a
# row of buttons, and the gaps and margins.
const BESIDES_TEXT_PX: float = 330.0


func setup(hud: Node, panel: PanelContainer, http: HTTPRequest) -> void:
	_hud = hud
	_panel = panel
	_decide_http = http
	var frame: StyleBox = XRTheme.box(XRTheme.INK, XRTheme.LINE, 14)
	frame.set_content_margin_all(24)
	panel.add_theme_stylebox_override("panel", frame)
	_title = panel.get_node("IVBox/CaseTitle")
	_summary = panel.get_node("IVBox/CaseSummary")
	_notice = panel.get_node("IVBox/AttributionNotice")
	_approve = panel.get_node("IVBox/Buttons/ApproveButton")
	_deny = panel.get_node("IVBox/Buttons/DenyButton")
	_approve.add_theme_stylebox_override("normal", XRTheme.box(Color("163b36"), Color("6ce0bb")))
	_deny.add_theme_stylebox_override("normal", XRTheme.box(Color("402635"), Color("ef99a9")))
	_approve.pressed.connect(_press_decision.bind("approve"))
	_deny.pressed.connect(_press_decision.bind("reject"))
	_approve.set_meta(HINT_META, "Approve this case (press twice)")
	_deny.set_meta(HINT_META, "Deny this case (press twice)")
	_later = _button("LaterButton", "Later", "Close the card and decide nothing. The case waits under Agents", put_off)
	_approve.get_parent().add_child(_later)
	_confirm_timer = Timer.new()
	_confirm_timer.one_shot = true
	_confirm_timer.timeout.connect(_disarm_confirmation)
	add_child(_confirm_timer)
	_decide_http.request_completed.connect(_on_decide_completed)
	_decide_http.timeout = DECIDE_TIMEOUT_SEC
	_pair_code_http = HTTPRequest.new()
	_pair_code_http.timeout = DECIDE_TIMEOUT_SEC
	add_child(_pair_code_http)
	_pair_code_http.request_completed.connect(_on_pairing_code_completed)
	_build_reasoning()
	_summary.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART  # a result's address has no spaces
	results = Results.new()
	add_child(results)
	results.setup(hud, self)


## `http_base` is the visionclaw-server origin (scheme + host + port); `nostr_auth` is the Rust
## NostrAuth that mints the NIP-98 header.
func configure(http_base: String, nostr_auth: RefCounted) -> void:
	_http_base = http_base.rstrip("/")
	_nostr_auth = nostr_auth
	results.configure(_http_base, nostr_auth)


func set_caps(caps: Dictionary) -> void:
	_caps = caps


func is_open() -> bool:
	return _panel.visible


## Whether a decision on this case is on its way.
func is_deciding(case_id: String) -> bool:
	return case_id == _pending_case_id


## Shows the card for a case that waits for the wearer.
func show_case(case_id: String, summary: String) -> void:
	var is_result: bool = results.has(case_id)
	var listed: String = summary
	if is_result:
		summary = results.body(case_id)
	# A first press answers what was on the card then, nothing shown since.
	if case_id != _current_case_id or _summary.text != summary:
		_disarm_confirmation()
		_card_shown_ms = Time.get_ticks_msec()
	if case_id != _current_case_id:
		_close_reasoning_keyboard()
		# What was written is about the other case. A decision already signed keeps its own.
		set_decision_reasoning(str(results.signed(case_id).get("reasoning", "")))
	_current_case_id = case_id
	_shown = results.shown(case_id)
	_make_room(is_result)
	_title.text = results.title(case_id) if is_result else "Waits for your decision"
	_title.set_meta(HINT_META, "Case %s" % case_id)
	_summary.text = summary if summary != "" else "Case %s" % case_id
	var signed: Dictionary = results.signed(case_id)
	_resting_notice = HEADSET_DECISION_NOTICE if signed.is_empty() \
			else SIGNED_NOTICE % ("Approve" if signed.get("action") == "approve" else "Deny")
	_may_decide = not is_result or results.encrypted()
	if not _may_decide:
		_resting_notice = Results.READ_ONLY
	for n: Control in [_approve, _deny]:
		n.visible = _may_decide
	_set_typing(_keyboard.visible)
	_notice.text = _resting_notice
	_panel.visible = true
	cases[case_id] = listed
	_hud.cases_changed()


## Closes the card. The case, if any, goes on waiting.
func put_off() -> void:
	_disarm_confirmation()
	_current_case_id = ""
	_close_reasoning_keyboard()
	_panel.visible = false
	_hud.cases_changed()


## The case has been decided, here or elsewhere.
func forget_case(case_id: String) -> void:
	cases.erase(case_id)
	if case_id == _current_case_id:
		put_off()
	else:
		_hud.cases_changed()


## Another server: its cases are not the last one's.
func forget_all() -> void:
	cases.clear()
	put_off()


## The card came out from under another screen: a press meant for that one must not decide.
func settle() -> void:
	_card_shown_ms = Time.get_ticks_msec()


## The hint line is hidden with the pages while the card is up, so the card says a notice.
func show_notice(text: String) -> void:
	var line: String = "⚠ " + text if text != "" else _resting_notice
	if _notice.text != line:
		_notice.text = line


# The first press of a decision button arms it; the second, on the same button
# and for the same case, submits.
func _press_decision(outcome: String) -> void:
	if Time.get_ticks_msec() - _card_shown_ms < CARD_SETTLE_MS:
		return
	var why: String = str(blocked.call()) if blocked.is_valid() else ""
	if why != "":
		_disarm_confirmation()
		_hud.flash_notice(why, 4.0)
		return
	if results.has(_current_case_id) and not results.encrypted():
		_disarm_confirmation()
		_hud.flash_notice("Not over an unencrypted connection. Decide in the forum.", 6.0)
		return
	if outcome == "approve" and results.has(_current_case_id) and not results.can_be_read(_current_case_id):
		_hud.flash_notice("This one is too long to read here. Approve it in the forum.", 6.0)
		return
	if _confirm_outcome == outcome:
		if Time.get_ticks_msec() - _confirm_armed_ms < CONFIRM_MIN_GAP_MS:
			_confirm_armed_ms = Time.get_ticks_msec()
			return
		_disarm_confirmation()
		_submit_decision(outcome)
		return
	_disarm_confirmation()
	if _current_case_id.is_empty():
		return
	_confirm_outcome = outcome
	_confirm_armed_ms = Time.get_ticks_msec()
	_refresh_decision_buttons()
	_confirm_timer.start(CONFIRM_SECONDS)


func _disarm_confirmation() -> void:
	if _confirm_timer != null:
		_confirm_timer.stop()
	_confirm_outcome = ""
	_refresh_decision_buttons()


func _refresh_decision_buttons() -> void:
	_approve.text = "Press again to approve" if _confirm_outcome == "approve" else "Approve"
	_deny.text = "Press again to deny" if _confirm_outcome == "reject" else "Deny"


## The human's own reasoning for the next decision, typed or dictated. Sent verbatim; the
## headset never writes one of its own.
func set_decision_reasoning(text: String) -> void:
	_decision_reasoning = text
	_refresh_reasoning_label()


func _button(node_name: String, text: String, hint: String, then: Callable) -> Button:
	var b := XRTheme.press_fire(Button.new()) as Button
	b.name = node_name
	b.text = text
	b.custom_minimum_size = Vector2(160, BTN_H)
	b.set_meta(HINT_META, hint)
	b.pressed.connect(then)
	return b


# The reasoning line and its button sit above Approve and Deny, and the keyboard takes the card's
# place while the human types. Whether a case needs a written rationale is the server's rule
# (rationale_required): nothing here decides it.
func _build_reasoning() -> void:
	var box: VBoxContainer = _panel.get_node("IVBox")
	var above: int = _approve.get_parent().get_index()
	_panel_anchor_top = _panel.anchor_top
	_small = Rect2(_panel.anchor_left, _panel.anchor_top, _panel.anchor_right - _panel.anchor_left,
			_panel.anchor_bottom - _panel.anchor_top)
	# Grow upwards: growing down put Approve and Deny below the edge of the panel, out of the
	# ray's reach.
	_panel.grow_vertical = Control.GROW_DIRECTION_BEGIN
	_reasoning_label = Label.new()
	_reasoning_label.name = "ReasoningLabel"
	_reasoning_label.set_meta(HINT_META, "The reasoning sent with your decision")
	_reasoning_label.autowrap_mode = TextServer.AUTOWRAP_WORD
	box.add_child(_reasoning_label)
	box.move_child(_reasoning_label, above)
	_reasoning_type_button = _button("ReasoningTypeButton", "Add your reasoning…",
			"Open the keyboard and type your own reasoning for this decision", open_reasoning_keyboard)
	box.add_child(_reasoning_type_button)
	box.move_child(_reasoning_type_button, above + 1)
	_keyboard = Keyboard.new()
	_keyboard.name = "ReasoningKeyboard"
	_keyboard.setup("type your reasoning", "Done →", "Keep what you typed as your reasoning")
	_keyboard.visible = false
	_keyboard.submitted.connect(func(text: String) -> void:
		set_decision_reasoning(text)
		_close_reasoning_keyboard())
	_keyboard.cancelled.connect(_close_reasoning_keyboard)
	box.add_child(_keyboard)
	_refresh_reasoning_label()


## Opens the keyboard on the card, with the reasoning already set.
func open_reasoning_keyboard() -> void:
	if _current_case_id.is_empty():
		return
	_disarm_confirmation()
	_set_typing(true)
	_keyboard.open(_decision_reasoning)


func _close_reasoning_keyboard() -> void:
	_set_typing(false)
	_card_shown_ms = Time.get_ticks_msec()  # Approve and Deny come back where the keys were


# A result takes the whole panel, for all of it is to be read. Its reasoning has one line, and
# the button for it stands beside the others.
func _make_room(is_result: bool) -> void:
	var at: Rect2 = LARGE if is_result else _small
	var box: Node = _panel.get_node("IVBox")
	var row: Node = _approve.get_parent() if is_result else box
	if _reasoning_type_button.get_parent() != row:
		_reasoning_type_button.reparent(row, false)
		if not is_result:
			box.move_child(_reasoning_type_button, _reasoning_label.get_index() + 1)
	_reasoning_label.max_lines_visible = 1 if is_result else -1
	_reasoning_label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS if is_result else TextServer.OVERRUN_NO_TRIMMING
	_panel_anchor_top = at.position.y
	_panel.anchor_left = at.position.x
	_panel.anchor_right = at.end.x
	_panel.anchor_top = at.position.y
	_panel.anchor_bottom = at.end.y


## Whether the large card shows all of `text`.
func fits(text: String) -> bool:
	var room: Vector2 = _panel.get_parent_control().size * LARGE.size - Vector2(48.0, BESIDES_TEXT_PX)
	var font: Font = _summary.get_theme_font("font")
	var size: Vector2 = font.get_multiline_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, room.x,
			_summary.get_theme_font_size("font_size"), -1, TextServer.BREAK_MANDATORY | TextServer.BREAK_WORD_BOUND | TextServer.BREAK_ADAPTIVE)
	return size.y <= room.y


func _set_typing(typing: bool) -> void:
	_keyboard.visible = typing
	for n: Control in [_summary, _notice, _approve.get_parent()]:
		n.visible = not typing
	for n: Control in [_reasoning_label, _reasoning_type_button]:
		n.visible = not typing and _may_decide
	_panel.anchor_top = 0.04 if typing else _panel_anchor_top


func _refresh_reasoning_label() -> void:
	_reasoning_label.text = "Your reasoning: %s" % _decision_reasoning if _decision_reasoning != "" \
			else "No reasoning written. Some cases need yours."


## The decision intent the headset sends: the action and the human's own
## reasoning. It claims no identity: the server finds the human's signer by
## this headset's device key, and attributes only what that signer signs.
func signer_decision_body(action: String, reasoning: String) -> Dictionary:
	return {"action": action, "reasoning": reasoning}


## Pairing needs proof that this headset holds its device key: the server
## issues a one-time code only to a request this headset signs (NIP-98), and
## the human types the code into the control centre's pairing form.
## Ask the server for a pairing code with a request signed by the device key.
func request_pairing_code() -> void:
	if _nostr_auth == null or _http_base.is_empty() or _pair_code_http == null:
		return
	var url := "%s/api/broker/headset-signer/device-codes" % _http_base
	var auth: String = _nostr_auth.nip98_header(url, "POST")
	var err := _pair_code_http.request(url, PackedStringArray([
		"Authorization: %s" % auth,
		"Content-Type: application/json",
	]), HTTPClient.METHOD_POST, "{}")
	if err != OK:
		push_warning("HUD: pairing code request failed to start (%d)" % err)


## What to show for a pairing code answer.
func pairing_code_notice(response_code: int, body_text: String) -> String:
	var parsed: Variant = JSON.parse_string(body_text) if not body_text.is_empty() else null
	var body: Dictionary = parsed if parsed is Dictionary else {}
	var code := str(body.get("device_code", ""))
	if response_code < 200 or response_code >= 300 or code.is_empty():
		return "Could not get a pairing code (HTTP %d)." % response_code
	return "Pair this headset in the web control centre: device key %s, code %s-%s (valid %d minutes)." % [
		_device_key(), code.substr(0, 4), code.substr(4), int(float(body.get("expires_in_secs", 300)) / 60.0)]


func _on_pairing_code_completed(
	result: int,
	response_code: int,
	_headers: PackedStringArray,
	body: PackedByteArray
) -> void:
	if result != HTTPRequest.RESULT_SUCCESS:
		_hud.flash_notice("The server could not be reached for a pairing code.", 6.0)
		return
	_hud.flash_notice(pairing_code_notice(response_code, body.get_string_from_utf8()), 30.0)


## This headset's device key (hex), which the human binds in the control centre.
func _device_key() -> String:
	if _nostr_auth == null:
		return ""
	return str(_nostr_auth.pubkey_hex())


## Whether a server answer ends a headset decision (anything but awaiting).
func signer_state_is_final(response_code: int, body_text: String) -> bool:
	if response_code < 200 or response_code >= 300:
		return true
	var parsed: Variant = JSON.parse_string(body_text) if not body_text.is_empty() else null
	var body: Dictionary = parsed if parsed is Dictionary else {}
	return str(body.get("state", "")) != "awaiting_signer"


## What to tell the operator, from the intent's answer or a state poll.
func signer_state_notice(response_code: int, body_text: String) -> String:
	var parsed: Variant = JSON.parse_string(body_text) if not body_text.is_empty() else null
	var body: Dictionary = parsed if parsed is Dictionary else {}
	var code := str(body.get("code", ""))
	if response_code < 200 or response_code >= 300:
		if code == "device_not_paired":
			return "This headset is not paired with your signer. Pair it from the web control centre with device key %s." % _device_key()
		if code == "rationale_required":
			return "This case needs your own written rationale before your signer is asked."
		return "Decision refused by the server (HTTP %d)." % response_code
	match str(body.get("state", "")):
		"awaiting_signer":
			return "Awaiting your signer: approve the decision there."
		"applied":
			if not bool(body.get("attributed", false)):
				return "Signed, but recorded unattributed: not applied."
			if str(body.get("approver_label", "")) == "custodial":
				return "Signed with a custodial (agent-held) key and applied."
			return "Signed by you and applied."
		"refused":
			return "Refused: %s" % str(body.get("error", code))
		"recorded":
			return "%s. The forum has your decision." % str(body.get("outcome", "")).capitalize()
		"kept":
			return "Signed, but not in the forum yet. %s Press again to send the same." % str(body.get("error", ""))
		"decided_in_forum":
			return "Somebody has already %s this in the forum. That stands." % str(body.get("outcome", "decided"))
		"timed_out":
			return "Your signer did not answer in time. The case stays open."
	return "Unexpected answer from the server (HTTP %d)." % response_code


## Where a decision goes, and what it says: [url, body].
func decision_request(case_id: String, outcome: String) -> Array:
	var body := signer_decision_body(outcome, _decision_reasoning)
	if results.has(case_id):
		body["shown"] = _shown
		return [results.url(case_id), body]
	return ["%s/api/broker/cases/%s/signer-decisions" % [_http_base, case_id], body]


# POST the decision intent (power-user-gated, NIP-98 with the device key). The
# server answers 202 while it asks the human's signer; the HUD then polls the
# request until it is applied, refused or timed out. The intent is emitted
# immediately so the loop is observable before the round-trip resolves.
func _submit_decision(outcome: String) -> void:
	if _current_case_id.is_empty():
		push_warning("HUD: no case selected for decision")
		return
	if not _pending_case_id.is_empty():
		push_warning("HUD: a decision is already in flight; ignoring new submission")
		return
	var case_id := _current_case_id
	if not _caps.is_empty() and not BackendCaps.supports(_caps, BackendCaps.INTERVENTION):
		_hud.flash_notice(BackendCaps.UNSUPPORTED_HINT, 4.0)
		return
	_hud.decision_submitted.emit(case_id, outcome)
	if _nostr_auth == null or _http_base.is_empty() or _decide_http == null:
		push_warning("HUD: intervention not configured; decision not dispatched")
		return
	var asked: Array = decision_request(case_id, outcome)
	var url: String = asked[0]
	var body: Dictionary = asked[1]
	var auth: String = _nostr_auth.nip98_header(url, "POST")
	var headers := PackedStringArray([
		"Authorization: %s" % auth,
		"Content-Type: application/json",
	])
	var err := _decide_http.request(url, headers, HTTPClient.METHOD_POST, JSON.stringify(body))
	if err != OK:
		push_warning("HUD: decide request failed to start (%d)" % err)
		return
	_last_outcome = outcome
	_pending_case_id = case_id
	_signer_request_id = ""


# GET the state of the decision awaiting the human's signer.
func _poll_signer_request() -> void:
	if _signer_request_id.is_empty() or _nostr_auth == null or _decide_http == null:
		return
	var url := "%s/api/broker/signer-decisions/%s" % [_http_base, _signer_request_id]
	var auth: String = _nostr_auth.nip98_header(url, "GET")
	var err := _decide_http.request(url, PackedStringArray(["Authorization: %s" % auth]), HTTPClient.METHOD_GET)
	if err != OK:
		push_warning("HUD: signer state poll failed to start (%d)" % err)
		_finish_signer_decision(false)


func _finish_signer_decision(applied: bool, keep: bool = false) -> void:
	var decided_case := _pending_case_id
	_pending_case_id = ""
	_signer_request_id = ""
	if not keep:
		_decision_reasoning = ""
		_refresh_reasoning_label()
	_hud.case_decided.emit(decided_case, _last_outcome, applied)
	if applied:
		forget_case(decided_case)


func _on_decide_completed(
	result: int,
	response_code: int,
	_headers: PackedStringArray,
	body: PackedByteArray
) -> void:
	if result != HTTPRequest.RESULT_SUCCESS:
		push_warning("HUD: decide failed for %s (result=%d)" % [_pending_case_id, result])
		_hud.flash_notice("The server could not be reached. The case stays open.", 6.0)
		_finish_signer_decision(false)
		return
	var text := body.get_string_from_utf8()
	_hud.flash_notice(signer_state_notice(response_code, text), 6.0)
	if response_code == 403 and text.contains("device_not_paired"):
		# Not paired yet: fetch a pairing code for the human to type in.
		request_pairing_code()
	if not signer_state_is_final(response_code, text):
		if _signer_request_id.is_empty():
			var parsed: Variant = JSON.parse_string(text)
			if parsed is Dictionary:
				_signer_request_id = str(parsed.get("request_id", ""))
		if _signer_request_id.is_empty():
			_finish_signer_decision(false)
			return
		get_tree().create_timer(SIGNER_POLL_SECONDS).timeout.connect(_poll_signer_request)
		return
	var parsed_final: Variant = JSON.parse_string(text) if not text.is_empty() else null
	var final: Dictionary = parsed_final if parsed_final is Dictionary else {}
	var applied := response_code >= 200 and response_code < 300 \
		and str(final.get("state", "")) == "applied" and bool(final.get("attributed", false))
	var state: String = str(final.get("state", ""))
	if response_code >= 200 and response_code < 300 and state in ["recorded", "decided_in_forum", "kept"]:
		var over: String = _pending_case_id
		_finish_signer_decision(state == "recorded", state == "kept")
		if state == "decided_in_forum":
			forget_case(over)
		results.ask()
		return
	if not applied:
		push_warning("HUD: decision for %s not applied (code=%d)" % [_pending_case_id, response_code])
	_finish_signer_decision(applied)
