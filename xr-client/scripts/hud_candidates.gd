extends Node
## Used via `const Candidates := preload("res://scripts/hud_candidates.gd")`.
##
## Find › Questions (ADR-2282): one question of the co-analysis at a time, what speaks for and
## against it, and the wearer's verdict. The Rust class CandidateClient asks the server, holds the
## state and words everything; this lays it out and passes presses on. What is hidden until the
## wearer has judged never reaches it before.
##
## A server without the feature has no such page, and nothing says so.

const XRTheme := preload("res://scripts/xr_theme.gd")
const Widgets := preload("res://scripts/hud_widgets.gd")
const SecondPress := preload("res://scripts/second_press.gd")
const RoomMarks := preload("res://scripts/room_marks.gd")

const PAGE := "questions"
## Where the wearer is put if the page goes while they are on it.
const ELSEWHERE := "find"
## Between the rows: with less than the usual 12 px the page fits its 532.
const ROW_GAP: int = 3
## The page beside the rail: 1280 px without the panel's margins, the rail and a gap. A wrapped text
## has to know its width before it is first laid out, or it counts a line for each letter.
const PAGE_W: int = 976
## Lines kept free for the question and for a leaf (QUESTION_LINES and LEAF_LINES of wording.rs),
## so that no button moves when another one is shown.
const QUESTION_LINES: int = 3
const QUESTION_FONT: int = 24
const LEAF_LINES: int = 5
const NOTE_LINES: int = 2
## No verdict within this long of what it is about appearing: the press may have been meant for what
## was there before (the same wait as the decisions card's).
const SETTLE_MS: int = 800
const PRESS_AGAIN := "Press again"

var client: Node = ClassDB.instantiate(&"CandidateClient")
## Settled by the tests.
var shown_ms: int = 0

var page: VBoxContainer = null
var label: Label = null
var question: Label = null
var note: Label = null
var previous: Button = null
var middle: Button = null
var next: Button = null
## The shared room's: shows the open question there, takes that back, or opens somebody else's.
var room: Button = null
## All questions, or those about the page selected in the graph (ADR-2282, point 9). There only while a
## page is selected and no question is open, so it takes the room of the evidence.
var which_row: HBoxContainer = null
var all: Widgets.StateButton = null
var about: Widgets.StateButton = null
## Reads more of the list while it is narrowed. Next goes only through what was read then.
var more: Button = null
var leaf_row: HBoxContainer = null
var heading: Label = null
var leaf: Label = null
var leaf_back: Button = null
var leaf_on: Button = null
var verdict_row: HBoxContainer = null
## Written form of a verdict → its button.
var verdicts: Dictionary = {}
var second := SecondPress.new()

var _hud: Node = null
var _view: Dictionary = {"state": "absent"}
var _words: Dictionary = {}   # written form of a verdict → its words
var _leaf_at: int = 0


func setup(hud: Node) -> void:
	_hud = hud
	name = "Candidates"
	add_child(client)
	add_child(second)
	second.too_soon.connect(func() -> void: _hud.flash_notice(SecondPress.TOO_SOON, 4.0))
	second.forgotten.connect(_refresh_verdicts)
	client.changed.connect(_on_changed)
	client.marked.connect(_refresh_note)


func build(w: Widgets) -> Dictionary:
	page = w.page(ROW_GAP)
	label = w.line("", "What these questions are worth so far", Widgets.SMALL)
	label.add_theme_color_override("font_color", XRTheme.AMBER)
	page.add_child(label)
	question = _text(QUESTION_FONT, QUESTION_LINES)
	question.custom_minimum_size.x = PAGE_W
	page.add_child(question)
	var ways := w.row("Ways")
	previous = w.button("Previous", client.previous, "The question before this one")
	middle = w.button("", _press_middle, "")
	next = w.button("Next", client.next, "The next question")
	for b: Button in [previous, middle, next]:
		ways.add_child(b)
	room = w.button("", _press_room, "")
	ways.add_child(room)
	page.add_child(ways)
	which_row = w.row("Which")
	all = w.state(client.all_words(), client.show_about.bind(false), "Goes through every question")
	about = w.state("", client.show_about.bind(true), "Goes through the questions that name the page selected in the graph")
	which_row.add_child(all)
	which_row.add_child(about)
	more = w.button("", client.read_more, "Asks the server for the next questions of the whole list")
	which_row.add_child(more)
	for b: Button in [all, about, more]:
		b.add_theme_font_size_override("font_size", Widgets.SMALL)  # three of them fit beside the rail
	page.add_child(which_row)
	page.add_child(_build_leaf(w))
	verdict_row = w.row("Verdicts")
	for v: PackedStringArray in client.verdicts():
		var b := w.button(v[1], _press_verdict.bind(v[0]), "Your verdict on this question. It changes nothing in the graph")
		b.name = "Verdict_%s" % v[0]
		b.add_theme_font_size_override("font_size", Widgets.SMALL)
		verdict_row.add_child(b)
		verdicts[v[0]] = b
		_words[v[0]] = v[1]
	page.add_child(verdict_row)
	note = _text(Widgets.SMALL, NOTE_LINES)
	note.custom_minimum_size.x = PAGE_W
	note.add_theme_color_override("font_color", XRTheme.MUTED)
	page.add_child(note)
	page.visibility_changed.connect(_settle)
	_refresh()
	return {PAGE: page}


func _build_leaf(w: Widgets) -> Control:
	leaf_row = w.row("Leaf")
	var column := w.page(0)
	column.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	heading = w.line("", "", Widgets.SMALL)
	heading.add_theme_color_override("font_color", XRTheme.CYAN)
	column.add_child(heading)
	leaf = _text(Widgets.SMALL, LEAF_LINES)
	# Its lines are broken already (wording.rs), so that it is as many as were counted.
	leaf.autowrap_mode = TextServer.AUTOWRAP_OFF
	column.add_child(leaf)
	leaf_row.add_child(column)
	var turn := w.page()
	turn.alignment = BoxContainer.ALIGNMENT_CENTER  # clear of the rows over and under them
	leaf_back = w.button("▲", _turn.bind(-1), "Back a page of the evidence")
	leaf_on = w.button("▼", _turn.bind(1), "On to the next page of the evidence")
	for b: Button in [leaf_back, leaf_on]:
		b.custom_minimum_size.x = Widgets.BTN_H + 8
		turn.add_child(b)
	leaf_row.add_child(turn)
	return leaf_row


# A text that keeps the room of `lines` lines, however many it has.
func _text(font_size: int, lines: int) -> Label:
	var l := Label.new()
	l.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	l.add_theme_font_size_override("font_size", font_size)
	l.add_theme_constant_override("line_spacing", 0)
	l.custom_minimum_size.y = ceilf((load(XRTheme.FONT_PATH) as Font).get_height(font_size)) * lines
	return l


# --- the server --------------------------------------------------------------------------

## The server's origin, and the NostrAuth that signs for this headset (null without a key).
func configure(http_base: String, nostr_auth: RefCounted) -> void:
	client.configure(http_base, nostr_auth)


## Each new connection is asked once whether it has questions.
func set_connected(connected: bool) -> void:
	client.set_connected(connected)


## The shared room this headset is in, by its id; "" for none. It goes with a verdict given there, and
## leaving it takes back what was shown (ADR-2282, point 7).
func set_room(room_urn: String) -> void:
	client.set_room(room_urn)


## The page of the node selected in the graph, by its name; "" for none. Nothing is sent because of it.
func set_page(page_name: String) -> void:
	client.select_page(page_name)


## Everybody else in the room (`participants_changed`): which question each of them shows.
func set_people(people: Array) -> void:
	var ids := PackedStringArray()
	var names := PackedStringArray()
	for p: Dictionary in people:
		if p.get("candidate") is String:
			ids.append(p["candidate"])
			names.append(RoomMarks.name_of(p))
	client.room_shows(ids, names)


## Whether the page is to be offered.
func is_there() -> bool:
	return _view["state"] != "absent"


func _on_changed() -> void:
	var was: Dictionary = _view
	_view = client.view()
	if _view["state"] != was["state"] or _view.get("question", "") != was.get("question", ""):
		_leaf_at = 0
		_settle()
	if is_there() != (was["state"] != "absent"):
		_offer()
	# Once, when somebody begins to show one: the wearer may be at another page, or at none.
	var said: String = _view.get("room_note", "")
	if said != "" and was.get("room_note", "") == "" and _view["room_button"] == client.open_theirs_words():
		_hud.flash_notice(said, 4.0)
	_refresh()


# The button on the rail comes and goes with the feature.
func _offer() -> void:
	if page == null:
		return
	if is_there():
		_hud._rail_buttons[PAGE].visible = _hud.active_place() == ELSEWHERE
		return
	_hud._rail_buttons[PAGE].visible = false
	if _hud.active_page() == PAGE:
		_hud.show_page(ELSEWHERE)
	elif _hud._last_page.get(ELSEWHERE, "") == PAGE:
		_hud._last_page.erase(ELSEWHERE)


# --- what is shown -----------------------------------------------------------------------

func _refresh() -> void:
	if page == null:
		return
	if not is_there():
		for l: Label in [label, question, heading, leaf, note]:
			l.text = ""  # nothing of the last server is kept
		about.text = ""
		which_row.hide()
		return
	label.text = _view["label"]
	question.text = _view["question"]
	previous.disabled = not _view["can_previous"]
	next.disabled = not _view["can_next"]
	var says: Array = _middle_says()
	middle.text = says[0]
	middle.set_meta(Widgets.HINT_META, says[1])
	middle.disabled = not (_view["can_open"] or _view["can_ask_again"] or _view["can_close"])
	room.text = _view["room_button"]
	room.visible = room.text != ""
	room.set_meta(Widgets.HINT_META, _view["room_hint"])
	about.text = _view["about_button"]
	about.show_on(_view["is_narrowed"])
	all.show_on(not _view["is_narrowed"])
	more.text = _view["more_button"]
	more.visible = more.text != ""
	more.disabled = not _view["can_read_more"]
	which_row.visible = about.text != ""
	leaf_row.visible = not _view["headings"].is_empty()
	verdict_row.visible = leaf_row.visible
	_refresh_leaf()
	_refresh_verdicts()


func _middle_says() -> Array:
	if _view["can_ask_again"]:
		return ["Ask again", "Asks the server once more"]
	if _view["can_open"]:
		return ["Open", "Shows what speaks for and against it, and marks its pages in the graph"]
	return ["Close" if _view["can_close"] else "…", "Leaves this question and takes its marks away"]


func _press_middle() -> void:
	if _view["can_ask_again"]:
		client.ask_again()
	elif _view["can_open"]:
		client.open()
	else:
		client.close()


func _press_room() -> void:
	client.press_room()
	if _view["room_shown"]:
		_hud.flash_notice(_view["room_hint"], 4.0)


func _refresh_leaf() -> void:
	var headings: PackedStringArray = _view["headings"]
	var here: bool = _leaf_at < headings.size()
	heading.text = "%d/%d  %s" % [_leaf_at + 1, headings.size(), headings[_leaf_at]] if here else ""
	leaf.text = _view["texts"][_leaf_at] if here else ""
	leaf_back.disabled = _leaf_at == 0
	leaf_on.disabled = _leaf_at + 1 >= headings.size()


func _turn(by: int) -> void:
	_leaf_at = clampi(_leaf_at + by, 0, maxi(0, _view["headings"].size() - 1))
	_refresh_leaf()


func _refresh_verdicts() -> void:
	if page == null or not is_there():
		return
	for v: String in verdicts:
		var b: Button = verdicts[v]
		b.disabled = not _view["can_judge"]
		b.text = PRESS_AGAIN if second.what == v else ("● " if _view["own"] == v else "") + str(_words[v])
	_refresh_note()


func _refresh_note() -> void:
	if page == null or not is_there():
		return
	if second.what != null:
		note.text = ("Press again to give “%s”. It cannot be taken back. %s" % [_words[second.what], client.recorded_words()]).strip_edges()
		return
	var place: String = _view["place"]
	# Two lines have no room for all of it, and who is at the same question is the news. That it is
	# shown to the room is on the button too.
	var room_note: String = _view["room_note"]
	if _view["room_shown"] and room_note == "":
		place = "%s, open in the room" % place if place != "" else "Open in the room"
	var last: String = room_note if room_note != "" else str(client.marked_words())
	note.text = " ".join([place + "." if place != "" else "", _view["note"], last]).strip_edges()


# --- the verdict -------------------------------------------------------------------------

# What is before the wearer is new: neither a first press on what was there before nor the time it
# has been read counts.
func _settle() -> void:
	shown_ms = Time.get_ticks_msec()
	second.forget()


# The first verdict cannot be taken back and opens what was hidden, so it takes two presses; a
# revision takes one (ADR-2282, point 6).
func _press_verdict(verdict: String) -> void:
	if not _view["can_judge"]:
		return
	if Time.get_ticks_msec() - shown_ms < SETTLE_MS:
		_hud.flash_notice(SecondPress.TOO_SOON, 4.0)
		return
	# Out of sight, or the like: the same reasons as for a decision.
	var blocked: Callable = _hud.decisions.blocked
	var why: String = str(blocked.call()) if blocked.is_valid() else ""
	if why != "":
		second.forget()
		_hud.flash_notice(why, 4.0)
		return
	if _view["is_revision"] or second.press(verdict):
		client.give(verdict)
	else:
		_refresh_verdicts()
