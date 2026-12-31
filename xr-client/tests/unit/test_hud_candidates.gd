extends "res://addons/gut/test.gd"
const HeldPress := preload("res://tests/unit/held_press.gd")

# Find › Questions (ADR-2282): the panel's page, driven through its buttons, against a server on
# this machine that gives the replies of tests/candidate-replies.json at the root of the repository.
# Those are written by the types of the real server.


class FakePage:
	extends "res://scripts/hud_candidates.gd"
	var told: Array = []

	func set_page(page_name: String) -> void:
		told.append(page_name)


class FakeStore:
	extends RefCounted

	func meta_id_of(id: int) -> String:
		return "Page %d" % id


const TABS := "HudViewport/HudControl/Root/Tabs"
const BODY_END := "\r\n\r\n"
const CANARY := "planted-canary"
const LINK := "/api/candidates/urn:visionclaw:candidate:sha256-12-000000000001"
const CHAIN := "/api/candidates/urn:visionclaw:candidate:sha256-12-000000000002"
const ASKED := "“heats” is not recorded between The Copper Kettle and The Moss Teapot. Should it be?"
const LIST := "/api/candidates?limit=20"

var _server: TCPServer
var _hud: Node3D
var _c: Node
var _replies: Dictionary


func before_each() -> void:
	var text: String = FileAccess.get_file_as_string(ProjectSettings.globalize_path("res://").path_join("../tests/candidate-replies.json"))
	var all: Dictionary = JSON.parse_string(text.replace("made-up-method", CANARY))
	_replies = {"list": all["list"][0], "blind": all["blind"][0], "revealed": all["revealed"][0], "changed": all["conflicts"]["basis-changed"]}
	_replies["changed"]["candidate"]["basis"] = "0".repeat(64)
	_server = TCPServer.new()
	assert_eq(_server.listen(0, "127.0.0.1"), OK)
	_hud = (load("res://scenes/HUD.tscn") as PackedScene).instantiate()
	add_child_autofree(_hud)
	await get_tree().process_frame
	_c = _hud.candidates


func after_each() -> void:
	_server.stop()


func _connect() -> void:
	_hud.configure_intervention("http://127.0.0.1:%d" % _server.get_local_port(), NostrAuth.create("01".repeat(32)))
	_hud._on_connection_status(true)


# As JSON. Godot reads every number as a float, and the server writes whole ones without a point.
func _written(reply: Variant) -> String:
	return JSON.stringify(reply).replace(".0,", ",").replace(".0}", "}")


# Answers the next request for questions and gives {line, auth, body}; {} if none comes within
# `turns` frames. Other parts of the panel ask this server for things too, and get a 404.
func _answer(status: int, reply: Variant, turns: int = 600) -> Dictionary:
	var peer: StreamPeerTCP = null
	var raw := PackedByteArray()
	for i: int in turns:
		await get_tree().process_frame
		if peer == null:
			if not _server.is_connection_available():
				continue
			peer = _server.take_connection()
		peer.poll()
		if peer.get_available_bytes() > 0:
			raw.append_array(peer.get_data(peer.get_available_bytes())[1])
		var end: int = raw.get_string_from_ascii().find(BODY_END)
		if end < 0:
			continue
		var out := {"line": "", "auth": "", "length": 0}
		for line: String in raw.slice(0, end).get_string_from_ascii().split("\r\n"):
			if out["line"] == "":
				out["line"] = line.trim_suffix(" HTTP/1.1")
			elif line.to_lower().begins_with("authorization:"):
				out["auth"] = line.get_slice(":", 1).strip_edges()
			elif line.to_lower().begins_with("content-length:"):
				out["length"] = int(line.get_slice(":", 1))
		out["body"] = raw.slice(end + BODY_END.length()).get_string_from_utf8()
		if (out["body"] as String).to_utf8_buffer().size() < int(out["length"]):
			continue
		if not (out["line"] as String).contains("/api/candidates"):
			peer.put_data("HTTP/1.1 404 X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_utf8_buffer())
			peer = null
			raw.clear()
			continue
		var text: PackedByteArray = (reply if reply is String else _written(reply)).to_utf8_buffer()
		var read := [false]
		_c.client.changed.connect(func() -> void: read[0] = true, CONNECT_ONE_SHOT)
		peer.put_data(("HTTP/1.1 %d X\r\nContent-Length: %d\r\nConnection: close\r\n\r\n" % [status, text.size()]).to_utf8_buffer() + text)
		for k: int in turns:
			if read[0]:
				break
			await get_tree().process_frame
		assert_true(read[0], "the answer was read")
		return out
	return {}


func _open() -> void:
	_connect()
	await _answer(200, _replies["list"])
	_hud.show_page("questions")
	_c.middle.pressed.emit()
	await _answer(200, _replies["blind"])
	assert_eq(_c._view["state"], "blind")


func _judge(verdict: String, presses: int = 2) -> void:
	_c.shown_ms -= _c.SETTLE_MS
	for i: int in presses:
		_c.verdicts[verdict].pressed.emit()
		if i + 1 < presses:
			HeldPress.of(_c.second).seen()


func _on_rail() -> Array:
	var rail: Node = _hud.get_node(TABS + "/Rail")
	var up: Array = rail.get_children().filter(func(b: Button) -> bool: return b.visible)
	return up.map(func(b: Button) -> String: return b.text)


# Every text the wearer could see on the panel, shown or not.
func _all_text() -> String:
	var out: PackedStringArray = [str(_c._view)]
	for n: Node in _hud.find_children("*", "", true, false):
		if n is Label or n is Button:
			out.append(n.text + str(n.get_meta(&"hint", "")))
	return "\n".join(out)


func _shown_text() -> String:
	var up: Array = _hud.find_children("*", "", true, false).filter(func(n: Node) -> bool:
		return (n is Label or n is Button) and n.is_visible_in_tree())
	return "\n".join(up.map(func(n: Node) -> String: return n.text))


# --- there, or not there ------------------------------------------------------------------

func test_a_server_without_the_feature_shows_nothing_and_is_asked_once() -> void:
	_hud.show_page("find")
	var before: Array = _on_rail()
	_hud._on_connection_status(true)
	for i: int in 3:
		await get_tree().process_frame
	var before_text: String = _shown_text()
	_hud._on_connection_status(false)
	_connect()
	# The scene tells the panel of its server again and again.
	_hud.configure_intervention("http://127.0.0.1:%d/" % _server.get_local_port(), _hud.decisions._nostr_auth)
	var asked: Dictionary = await _answer(404, "")
	assert_eq(asked["line"], "GET " + LIST)
	assert_string_starts_with(asked["auth"], "Nostr ")
	assert_eq(_on_rail(), before)
	assert_does_not_have(before, "Questions")
	assert_eq(_shown_text(), before_text, "not a word about it")
	assert_eq(await _answer(404, "", 60), {}, "not asked again")
	_hud._on_connection_status(false)
	_hud._on_connection_status(true)
	assert_eq((await _answer(404, ""))["line"], "GET " + LIST, "a new connection is a new question")


func test_without_a_key_nothing_is_asked() -> void:
	_hud.configure_intervention("http://127.0.0.1:%d" % _server.get_local_port(), null)
	_hud._on_connection_status(true)
	assert_eq(await _answer(200, _replies["list"], 60), {})
	assert_false(_c.is_there())


func test_the_page_comes_under_find_and_goes_with_the_connection() -> void:
	_hud.show_page("find")
	_connect()
	await _answer(200, _replies["list"])
	assert_eq(_on_rail(), ["By name", "Memory", "Query", "Questions"])
	_hud.show_page("agents")
	assert_does_not_have(_on_rail(), "Questions")
	_hud.show_page("questions")
	assert_eq(_c.question.text, ASKED)
	_hud._on_connection_status(false)
	assert_eq(_hud.active_page(), "find", "it does not leave the wearer on a page that is gone")
	assert_eq(_on_rail(), ["By name", "Memory", "Query"])
	assert_eq(_c.question.text, "", "nor keeps its words")
	# It is not the page Find comes back to either.
	_connect()
	await _answer(200, _replies["list"])
	_hud.show_page("questions")
	_hud.show_page("agents")
	_hud._on_connection_status(false)
	_hud.show_place("find")
	assert_eq(_hud.active_page(), "find")


func test_a_server_that_is_not_ready_can_be_asked_again() -> void:
	_connect()
	await _answer(503, {"error": "unavailable"})
	_hud.show_page("questions")
	assert_eq(_c.middle.text, "Ask again")
	assert_string_contains(_c.note.text, "cannot be answered now")
	assert_true(_c.next.disabled and _c.previous.disabled)
	assert_false(_c.verdict_row.visible)
	_c.middle.pressed.emit()
	assert_eq((await _answer(200, _replies["list"]))["line"], "GET " + LIST)
	assert_eq(_c.middle.text, "Open")


# --- a question ---------------------------------------------------------------------------

func test_a_question_is_opened_read_and_left() -> void:
	await _open()
	assert_string_contains(_c.label.text, "Synthetic data")
	assert_string_contains(_c.label.text, "No method has passed its test yet.")
	assert_eq(_c.question.text, ASKED)
	assert_true(_c.client.question_open())
	assert_true(_c.leaf_row.visible and _c.verdict_row.visible)
	var of: int = _c._view["headings"].size()
	assert_eq(_c.heading.text, "1/%d  Passage for it, 1 of 4 · The Copper Kettle" % of)
	assert_eq(_c.leaf.text, "Kettles heat.")
	assert_true(_c.leaf_back.disabled)
	for i: int in of + 2:
		_c.leaf_on.pressed.emit()
	assert_true(_c.leaf_on.disabled)
	assert_string_starts_with(_c.heading.text, "%d/%d" % [of, of])
	_c.next.pressed.emit()
	assert_false(_c.client.question_open(), "the marks of the last one go at once")
	assert_eq((await _answer(404, ""))["line"], "GET " + CHAIN)
	assert_eq((await _answer(200, _replies["list"]))["line"], "GET " + LIST, "is the feature still there?")
	assert_string_contains(_c.note.text, "no longer available")
	_c.previous.pressed.emit()
	_c.middle.pressed.emit()
	assert_eq((await _answer(200, _replies["blind"]))["line"], "GET " + LINK)
	_c.middle.pressed.emit()
	assert_eq(_c._view["state"], "list")
	assert_false(_c.client.question_open())


func test_what_is_hidden_never_reaches_a_script_before_the_verdict() -> void:
	var planted: Dictionary = _replies["blind"].duplicate(true)
	for key: String in ["findings", "verdicts", "verdictRemoved"]:
		planted[key] = _replies["revealed"][key]
	planted["method"] = CANARY
	planted["passagesFor"][0]["foundBy"] = CANARY
	assert_string_contains(JSON.stringify(planted), CANARY)
	_connect()
	await _answer(200, _replies["list"])
	_hud.show_page("questions")
	_c.middle.pressed.emit()
	await _answer(200, planted)
	assert_eq(_c._view["state"], "blind")
	assert_false(_all_text().contains(CANARY))
	for m: Dictionary in _c.client.get_property_list():
		assert_false(str(_c.client.get(m["name"])).contains(CANARY), m["name"])
	_judge("wrong")
	assert_false(_all_text().contains(CANARY), "nor while it is sent")
	await _answer(200, _replies["revealed"])
	assert_true(_all_text().contains(CANARY), "after it, it is shown")


# --- the verdict --------------------------------------------------------------------------

func test_the_first_verdict_takes_two_presses_and_a_revision_one() -> void:
	await _open()
	_c.verdicts["wrong"].pressed.emit()
	assert_null(_c.second.what, "a press meant for what was there before does not count")
	_judge("wrong", 1)
	assert_eq(_c.verdicts["wrong"].text, "Press again")
	assert_string_contains(_c.note.text, "cannot be taken back")
	_c.verdicts["wrong"].pressed.emit()
	assert_eq(_c._view["state"], "blind", "too soon to have been read")
	_c.verdicts["cannot-tell"].pressed.emit()
	assert_eq(_c._view["state"], "blind", "another verdict is a first press again")
	assert_eq(_c.verdicts["wrong"].text, "Wrong")
	HeldPress.of(_c.second).seen()
	_c.verdicts["cannot-tell"].pressed.emit()
	assert_eq(_c._view["state"], "pending")
	assert_true(_c.verdicts["wrong"].disabled and _c.middle.disabled and _c.next.disabled)
	var sent: Dictionary = await _answer(200, _replies["revealed"])
	assert_eq(sent["line"], "POST %s/verdicts" % LINK)
	assert_eq(JSON.parse_string(sent["body"]), {"verdict": "cannot-tell", "basis": _replies["blind"]["basis"], "revision": false})
	assert_eq(_c._view["state"], "revealed")
	assert_eq(_c.verdicts["worth-pursuing"].text, "● Worth pursuing", "what the server has of the wearer")
	assert_string_contains(_c.heading.text, "Verdicts")

	_c.verdicts["already-known"].pressed.emit()
	assert_eq(_c._view["state"], "revealed", "the second press bounced")
	_judge("already-known", 1)
	assert_eq(_c._view["state"], "pending", "a revision takes one")
	sent = await _answer(200, _replies["revealed"])
	assert_true(JSON.parse_string(sent["body"])["revision"])


func test_evidence_that_changed_is_read_again_before_it_is_judged() -> void:
	await _open()
	_judge("wrong")
	await _answer(409, _replies["changed"])
	assert_eq(_c._view["state"], "conflict")
	assert_string_contains(_c.heading.text, "Your verdict was not stored")
	assert_string_contains(_c.leaf.text, "Read it again")
	_c.verdicts["wrong"].pressed.emit()
	assert_null(_c.second.what, "it has to be before them for a while first")
	_judge("wrong")
	var sent: Dictionary = await _answer(409, {"error": "already-given"})
	assert_eq(JSON.parse_string(sent["body"])["basis"], _replies["changed"]["candidate"]["basis"])
	assert_eq((await _answer(200, _replies["revealed"]))["line"], "GET " + LINK)
	assert_eq(_c._view["state"], "revealed")


func test_a_verdict_waits_for_what_a_decision_waits_for() -> void:
	await _open()
	_hud.decision_blocked = func() -> String: return "Not now."
	_judge("wrong")
	assert_eq(_c._view["state"], "blind")
	assert_null(_c.second.what)


func test_leaving_the_page_forgets_a_first_press() -> void:
	await _open()
	_judge("wrong", 1)
	assert_eq(_c.second.what, "wrong")
	_hud.show_page("memory")
	assert_null(_c.second.what)


# --- in a shared room (ADR-2282, point 7) --------------------------------------------------

const ROOM := "urn:visionclaw:room:sha256-12-0123456789ab"
const QUESTION_ID := "urn:visionclaw:candidate:sha256-12-000000000001"
const OTHER_ID := "urn:visionclaw:candidate:sha256-12-00000000000f"


# Longer than the page waits before it asks for what somebody shows (STANDS_STILL_SEC of client.rs).
func _stands_still() -> void:
	await get_tree().create_timer(0.6).timeout


func _ben(question: Variant = null, name_: String = "Ben") -> Array:
	var p := {"did": "did:nostr:" + "b".repeat(64), "name": name_, "surface": "desk"}
	if question != null:
		p["candidate"] = question
	return [p]


func test_an_open_question_is_shown_only_on_request_and_taken_back() -> void:
	await _open()
	assert_false(_c.room.visible, "there is no room to show it to")
	_c.set_room(ROOM)
	assert_true(_c.room.visible)
	assert_eq(_c.room.text, "Show in the room")
	assert_eq(_c.client.shown_question(), "")
	_c.room.pressed.emit()
	assert_eq(_c.client.shown_question(), QUESTION_ID)
	assert_eq(_c.room.text, "Stop showing it")
	assert_string_starts_with(_c.note.text, "Question 1, open in the room.")
	_c.room.pressed.emit()
	assert_eq(_c.client.shown_question(), "")
	_c.room.pressed.emit()
	_c.middle.pressed.emit()
	assert_eq(_c._view["state"], "list")
	assert_eq(_c.client.shown_question(), "", "it is not open any more")


func test_leaving_the_room_takes_it_back_and_coming_back_does_not_show_it() -> void:
	await _open()
	_c.set_room(ROOM)
	_c.room.pressed.emit()
	_c.set_room("")
	assert_eq(_c.client.shown_question(), "")
	assert_false(_c.room.visible)
	_c.set_room(ROOM)
	assert_eq(_c.client.shown_question(), "")
	assert_eq(_c._view["state"], "blind", "the question itself stays open")


func test_a_verdict_given_in_a_room_names_it_and_leaves_what_is_shown() -> void:
	await _open()
	_c.set_room(ROOM)
	_c.room.pressed.emit()
	_judge("wrong", 1)
	assert_string_contains(_c.note.text, "recorded as given in a room")
	HeldPress.of(_c.second).seen()
	_c.verdicts["wrong"].pressed.emit()
	assert_eq(_c.client.shown_question(), QUESTION_ID)
	var sent: Dictionary = await _answer(200, _replies["revealed"])
	assert_eq(JSON.parse_string(sent["body"])["room"], ROOM)
	assert_eq(_c._view["state"], "revealed")
	assert_eq(_c.client.shown_question(), QUESTION_ID, "nothing tells the room of it")


func test_what_somebody_shows_is_asked_for_marked_and_opened() -> void:
	_connect()
	await _answer(200, _replies["list"])
	_hud.show_page("questions")
	_c.set_room(ROOM)
	_c.set_people(_ben(OTHER_ID))
	await _stands_still()
	assert_false(_c.room.visible, "not known yet")
	var theirs: Dictionary = _replies["blind"].duplicate(true)
	theirs["id"] = OTHER_ID
	var asked: Dictionary = await _answer(200, theirs)
	assert_eq(asked["line"], "GET /api/candidates/" + OTHER_ID)
	assert_string_starts_with(asked["auth"], "Nostr ")
	assert_true(_c.client.question_open(), "it is marked")
	assert_eq(_c.room.text, "Open the room’s question")
	assert_string_contains(_c.note.text, "Ben has a question open in the room.")
	_c.set_people(_ben(OTHER_ID))
	await _stands_still()
	assert_eq(await _answer(404, "", 60), {}, "not asked for again")
	_c.room.pressed.emit()
	await _answer(200, theirs)
	assert_eq(_c._view["state"], "blind")
	assert_string_contains(_c.note.text, "Ben has this question open too.")
	assert_eq(_c.client.shown_question(), "", "opening it is not showing it")
	_c.middle.pressed.emit()
	_c.set_people(_ben())
	assert_false(_c.client.question_open())
	assert_false(_c.room.visible)


func test_a_question_that_is_not_for_the_wearer_is_not_spoken_of() -> void:
	_connect()
	await _answer(200, _replies["list"])
	_hud.show_page("questions")
	var before: String = _shown_text()
	_c.set_room(ROOM)
	_c.set_people(_ben(OTHER_ID))
	await _stands_still()
	assert_eq((await _answer(404, ""))["line"], "GET /api/candidates/" + OTHER_ID)
	assert_eq(_shown_text(), before)
	assert_false(_c.client.question_open())
	_c.set_people(_ben("no identifier"))
	await _stands_still()
	assert_eq(await _answer(404, "", 60), {})
	assert_eq(_shown_text(), before)


func test_without_the_feature_nothing_is_asked_whatever_the_room_says() -> void:
	_connect()
	await _answer(404, "")
	_c.set_room(ROOM)
	_c.set_people(_ben(OTHER_ID))
	await _stands_still()
	assert_eq(await _answer(404, "", 60), {})
	assert_false(_c.is_there())


# --- the questions about the selected page (ADR-2282, point 9) -----------------------------

func _press_about() -> void:
	_c.about.pressed.emit()


# Every question the wearer comes past from the first one on, by its words.
func _walk() -> Array:
	var seen: Array = []
	while not _c.previous.disabled:
		_c.previous.pressed.emit()
	while _c.question.text != "":
		seen.append(_c.question.text)
		if _c.next.disabled:
			break
		_c.next.pressed.emit()
	return seen


func test_the_questions_about_the_selected_page_are_one_press_away() -> void:
	_replies["list"]["more"] = false
	_connect()
	await _answer(200, _replies["list"])
	_hud.show_page("questions")
	assert_false(_c.which_row.visible, "no page is selected")
	var all: Array = _walk()
	assert_eq(all.size(), 9)
	assert_eq(_c.all.text, "All questions")
	_c.set_page("Kiln Notes")
	assert_true(_c.about.is_visible_in_tree())
	assert_eq(_c.about.text, "About this page (2)")
	assert_eq(_walk(), all, "nothing is left out before the press")
	assert_eq([_c.all.on, _c.about.on], [true, false])
	_press_about()
	assert_eq([_c.all.on, _c.about.on], [false, true])
	assert_ne(_c.all.state_text(), _c.about.state_text(), "in a sign and a word, not in colour alone")
	assert_eq(_walk(), [all[2], all[3]], "in the order of the whole list")
	assert_string_starts_with(_c.note.text, "Question 2 of 2 about this page.")
	_c.set_page("Iron Stove")
	assert_eq(_walk(), [all[4], all[7], all[8]], "another page is selected")
	_c.set_page("No Such Page")
	assert_eq(_c.question.text, "")
	assert_eq(_c.note.text, "No questions about this page.")
	assert_true(_c.middle.disabled and _c.next.disabled and _c.previous.disabled)
	assert_eq(_c.about.text, "About this page (0)")
	_c.all.pressed.emit()
	assert_eq(_walk(), all)
	_press_about()
	_c.set_page("")
	assert_false(_c.which_row.visible)
	assert_eq(_walk(), all)
	assert_eq(await _answer(404, "", 60), {}, "the server is asked nothing for any of it")


func test_one_of_them_is_opened_and_left_like_any_other() -> void:
	_connect()
	await _answer(200, _replies["list"])
	_hud.show_page("questions")
	_c.set_page("Moss Teapot")
	assert_eq(_c.about.text, "About this page (6 so far)")
	_press_about()
	_c.middle.pressed.emit()
	assert_eq((await _answer(200, _replies["blind"]))["line"], "GET " + LINK)
	assert_eq([_c._view["state"], _c.question.text], ["blind", ASKED])
	assert_false(_c.which_row.visible, "it is about the list")
	assert_true(_c.leaf_row.visible)
	assert_true(_c.client.question_open())
	_c.set_room(ROOM)
	_c.room.pressed.emit()
	_judge("wrong", 1)
	_c.set_page("Iron Stove")
	assert_eq(_c.question.text, ASKED, "what is open stays open")
	assert_eq(_c.second.what, "wrong", "and the first press stands")
	assert_eq(_c.client.shown_question(), QUESTION_ID, "and the room is told nothing")
	_c.middle.pressed.emit()
	assert_ne(_c.question.text, ASKED)
	assert_string_starts_with(_c.note.text, "Question 1 of 3 so far about this page.")


func test_without_the_feature_a_selected_page_changes_nothing() -> void:
	_hud.show_page("find")
	_connect()
	await _answer(404, "")
	var before: Array = [_on_rail(), _shown_text(), _all_text()]
	watch_signals(_c.client)
	for page: String in ["Copper Kettle", "No Such Page", ""]:
		_c.set_page(page)
		assert_signal_not_emitted(_c.client, "changed", "nothing is even laid out again")
		assert_eq([_on_rail(), _shown_text(), _all_text()], before, page)
		assert_eq([_c.client.view()["state"], _c.client.view()["about_button"]], ["absent", ""])
	assert_eq(await _answer(404, "", 60), {})


func test_reading_on_is_a_press_of_its_own_and_opens_nothing() -> void:
	_connect()
	await _answer(200, _replies["list"])
	_hud.show_page("questions")
	_c.set_page("Kiln Notes")
	assert_false(_c.more.visible, "Next reads on in the whole list")
	_press_about()
	assert_eq(_walk().size(), 2)
	assert_true(_c.next.disabled, "it ends at the last question about the page")
	assert_true(_c.more.is_visible_in_tree() and not _c.more.disabled)
	assert_eq(_c.more.text, "More questions")
	assert_eq(await _answer(404, "", 60), {}, "nothing was asked for so far")
	_c.more.pressed.emit()
	assert_true(_c.more.disabled)
	# One about another page, and then one about this.
	var rest: Dictionary = _replies["list"].duplicate(true)
	rest["items"] = [rest["items"][0], rest["items"][3]]
	rest["more"] = false
	for i: int in 2:
		rest["items"][i]["id"] = OTHER_ID.left(-2) + "f%d" % i
	var last: String = _replies["list"]["items"][-1]["id"]
	assert_eq((await _answer(200, rest))["line"], "GET /api/candidates?after=%s&limit=20" % last)
	assert_eq(_c._view["state"], "list")
	assert_string_starts_with(_c.note.text, "Question 3 of 3 about this page.")
	assert_false(_c.more.visible, "there are no more")
	assert_eq(await _answer(404, "", 60), {}, "and none was opened")


# The server gives somebody without the role a 404 for a question as for the list.
func test_who_lost_the_role_keeps_no_list_and_no_number() -> void:
	for answers: Array in [[403], [404, 404]]:
		_connect()
		await _answer(200, _replies["list"])
		_hud.show_page("questions")
		_c.set_page("Moss Teapot")
		_press_about()
		_c.middle.pressed.emit()
		var lines: Array = []
		for status: int in answers:
			lines.append((await _answer(status, ""))["line"])
		assert_eq(lines, ["GET " + LINK, "GET " + LIST].slice(0, answers.size()))
		assert_false(_c.is_there())
		assert_eq(_hud.active_page(), "find")
		assert_eq([_c.about.text, _c.question.text, _c.which_row.visible], ["", "", false])
		_hud._on_connection_status(false)


func test_the_number_goes_with_the_feature() -> void:
	_connect()
	await _answer(200, _replies["list"])
	_hud.show_page("questions")
	_c.set_page("Moss Teapot")
	assert_eq(_c.about.text, "About this page (6 so far)")
	_connect()
	await _answer(403, "")
	assert_false(_c.is_there())
	assert_eq([_c.about.text, _c.which_row.visible], ["", false], "nothing of it is kept, also out of sight")


func test_the_choice_of_questions_fits_the_page() -> void:
	var host: Control = _hud.get_node(TABS)
	_connect()
	await _answer(200, _replies["list"])
	_hud.show_page("questions")
	_c.set_room(ROOM)
	_c.set_people(_ben(OTHER_ID, "Wm".repeat(12)))
	await _stands_still()
	var theirs: Dictionary = _replies["blind"].duplicate(true)
	theirs["id"] = OTHER_ID
	await _answer(200, theirs)
	for page: String in ["Copper Kettle", "No Such Page"]:
		_c.set_page(page)
		for i: int in 2:
			await get_tree().process_frame
			assert_true(_c.room.visible and _c.about.is_visible_in_tree())
			assert_false(_c.leaf_row.visible or _c.verdict_row.visible, "it stands where the evidence would")
			var need: Vector2 = _c.page.get_combined_minimum_size()
			assert_lte(need.x, host.size.x - _c.page.offset_left, "%s: width" % _c.about.text)
			assert_lte(need.y, host.size.y, "%s: height" % _c.about.text)
			assert_lte(_c.note.get_line_count(), _c.NOTE_LINES, _c.note.text)
			# As wide as it gets, with every button there is in this state.
			assert_eq(_c.more.visible, _c.about.on)
			_c.about.text = "About this page (999 so far)"
			_c.about.show_on(_c.about.on)  # measures its text
			assert_lte(_c.page.get_combined_minimum_size().x, host.size.x - _c.page.offset_left, "with 999")
			for b: Button in [_c.all, _c.about, _c.more]:
				assert_gte(b.get_combined_minimum_size().y, 54.0)
				assert_eq(b.action_mode, BaseButton.ACTION_MODE_BUTTON_PRESS)
			_press_about()


# However a node came to be selected: the scene has one way to select and one to let go.
func test_the_scene_tells_which_page_is_selected() -> void:
	var scene: Node3D = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	add_child_autofree(scene)
	await get_tree().process_frame
	var real: Node = scene.hud.candidates
	var page := FakePage.new()
	scene._vc_conn.client = FakeStore.new()
	scene._cs_conn.client = FakeStore.new()  # it would give a name to its nodes if it were asked
	scene.hud.candidates = page
	scene.select_volume_node(&"knowledge", &"visionclaw", 7)
	scene.select_volume_node(&"ontology", &"visionclaw", 8)
	scene.select_volume_node(&"codescape", &"codescape", 7)
	scene.clear_volume_selection()
	assert_eq(page.told, ["Page 7", "Page 8", "", ""], "Codescape has no pages")
	scene.hud.candidates = real
	page.client.free()
	page.second.free()
	page.free()


# --- it fits ------------------------------------------------------------------------------

func test_the_longest_texts_fit_and_the_question_is_not_cut() -> void:
	var host: Control = _hud.get_node(TABS)
	for word: String in ["Ash lamp and moss ", "WWWWWWWW ", "MMMMmmmm", "illi ", "名前", "Щёлочь "]:
		var asked: Dictionary = JSON.parse_string(JSON.stringify(_replies["blind"]).replace("The Copper Kettle", word.repeat(30)) \
				.replace("The Moss Teapot", word.repeat(30)).replace("Kettles heat.", word.repeat(200)))
		_connect()
		await _answer(200, _replies["list"])
		_hud.show_page("questions")
		_c.middle.pressed.emit()
		await _answer(200, asked)
		await get_tree().process_frame
		assert_eq(_c._view["state"], "blind", word)
		assert_string_ends_with(_c.question.text, "?")
		assert_lte(_c.question.get_line_count(), _c.QUESTION_LINES, word)
		for i: int in _c._view["headings"].size():
			assert_lte(_c.leaf.get_line_count(), _c.LEAF_LINES)
			assert_lte(_c.leaf.get_combined_minimum_size().x, _c.leaf.size.x + 0.5, "%s: %s" % [word, _c.heading.text])
			_c.leaf_on.pressed.emit()
		# The longest name the server passes on, with the room's button beside the others.
		_c.set_room(ROOM)
		_c.set_people(_ben(QUESTION_ID, "Wm".repeat(12)))
		_c.room.pressed.emit()
		assert_string_contains(_c.note.text, "has this question open too")
		for armed: bool in [false, true]:
			if armed:
				_judge("worth-pursuing", 1)
			await get_tree().process_frame
			assert_lte(_c.note.get_line_count(), _c.NOTE_LINES, _c.note.text)
			var need: Vector2 = _c.page.get_combined_minimum_size()
			assert_lte(need.y, host.size.y, "%s: height" % word)
			assert_lte(need.x, host.size.x - _c.page.offset_left, "%s: width" % word)
		_c.set_room("")
		_hud._on_connection_status(false)


func test_its_buttons_can_be_touched_and_fire_at_the_press() -> void:
	await _open()
	for b: Button in _c.page.find_children("*", "Button", true, false):
		assert_gte(b.get_combined_minimum_size().y, 54.0, b.text)
		assert_eq(b.action_mode, BaseButton.ACTION_MODE_BUTTON_PRESS, b.text)


func test_no_text_says_that_this_finds_more() -> void:
	await _open()
	_judge("wrong")
	await _answer(200, _replies["revealed"])
	var said: String = "\n".join([str(_c._view), _c.label.text, _c.question.text, _c.heading.text, _c.leaf.text, _c.note.text]).to_lower()
	for claim: String in ["discover", "improve", "better", "is false"]:
		assert_false(said.contains(claim), claim)


# A character that the font lacks comes from another font, for one more draw call.
func test_its_words_are_all_in_the_font_of_the_panel() -> void:
	var font: Font = (_hud.get_node("HudViewport/HudControl") as Control).get_theme_font("font", "Label")
	await _open()
	var texts: String = _all_text()
	_judge("worth-pursuing")
	await _answer(200, _replies["revealed"])
	assert_eq(_c._view["state"], "revealed")
	texts += _all_text()
	var missing: Dictionary = {}
	for i: int in texts.length():
		var c: int = texts.unicode_at(i)
		if c >= 32 and not font.has_char(c):
			missing[texts[i]] = true
	assert_eq(missing.keys(), [])
