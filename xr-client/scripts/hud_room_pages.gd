extends RefCounted

## Room: who is here, and the rooms that can be joined, by name. No server and no client keeps
## names of rooms, so a room is called by what it is to this headset: the one both clients open
## unless told otherwise, the one set up here, or one joined since the start.

const XRTheme := preload("res://scripts/xr_theme.gd")
const Widgets := preload("res://scripts/hud_widgets.gd")
const Keyboard := preload("res://scripts/hud_keyboard.gd")
const StateButton := preload("res://scripts/hud_state_button.gd")
## As `graph_scene.gd` DEFAULT_ROOM_URN and the desktop's roomStore.ts DEFAULT_ROOM.
const MAIN_ROOM := "urn:visionclaw:room:sha256-12-deadbeefcafe"
const PREFIX := "urn:visionclaw:room:sha256-12-"
const ID_LENGTH := 12
## The list scrolls beyond as many as fit.
const ROOMS_IN_VIEW := 3
const MOST_ROOMS := 12
## As many names as leave the rooms their place.
const MOST_NAMES := 6

var here: Label = null
var people: Label = null
var room_list: VBoxContainer = null
var keyboard: Keyboard = null
var id_status: Label = null

var _w: Widgets = null
var _join: Callable
var _box: Control = null
var _rooms: Array[String] = [MAIN_ROOM]
var _own: String = ""            # the one set up here, which the first connection is to
var _current: String = ""
var _connected: bool = false
var _people: Array = []
var _known: bool = false
var _barred: String = ""  # why this headset cannot enter a room at all


## `join` takes the room's full id.
func build(w: Widgets, join: Callable) -> Dictionary:
	_w = w
	_join = join
	var p := _w.page()
	_box = _w.page()
	here = _w.line("", "The room you share with others")
	_box.add_child(here)
	people = _w.prose("", 900.0, 24)
	people.name = "People"
	_box.add_child(people)
	_box.add_child(_w.header("Rooms"))
	var rooms: Array = _w.scroll_list(ROOMS_IN_VIEW * Widgets.BTN_H + (ROOMS_IN_VIEW - 1) * 8)
	room_list = rooms[1]
	room_list.name = "Rooms"
	_box.add_child(rooms[0])
	_box.add_child(_w.button("Join a room by its id…", open_keyboard, "For a room somebody has given you the id of"))
	p.add_child(_box)
	keyboard = Keyboard.new()
	keyboard.name = "RoomKeyboard"
	keyboard.setup("the last 12 characters of the id", "Join →", "Joins the room with this id")
	id_status = _w.line("An id ends in 12 characters, 0 to 9 and a to f. Type those.", "", Widgets.SMALL)
	keyboard.add_child(id_status)
	keyboard.move_child(id_status, 0)
	keyboard.visible = false
	keyboard.submitted.connect(_on_typed)
	keyboard.cancelled.connect(close_keyboard)
	p.add_child(keyboard)
	set_people([], false)
	set_room("")
	return {"room": p}


func open_keyboard(text: String = "") -> void:
	_box.visible = false
	keyboard.open(text)


func close_keyboard() -> void:
	keyboard.visible = false
	_box.visible = true
	id_status.text = "An id ends in 12 characters, 0 to 9 and a to f. Type those."


func _on_typed(text: String) -> void:
	var id: String = text.to_lower().replace(" ", "")
	if id.length() != ID_LENGTH or not id.is_valid_hex_number():
		id_status.text = "⚠ That is not an id: it needs 12 characters, 0 to 9 and a to f. You typed %d." % id.length()
		keyboard.open(text)
		return
	close_keyboard()
	_join.call(PREFIX + id)


static func room_name(urn: String) -> String:
	if urn == MAIN_ROOM:
		return "Main room"
	return "Room %s" % urn.right(6) if urn != "" else "No room"


## The room this headset is in, or is trying to join.
func set_room(urn: String) -> void:
	_current = urn.to_lower()
	if _own == "":
		_own = _current
	# The main room and this headset's own come first and stay; then the last visited.
	if _current != "" and not _current in [MAIN_ROOM, _own]:
		_rooms.erase(_current)
		_rooms.insert(1, _current)
	if _own != "" and _own != MAIN_ROOM:
		_rooms.erase(_own)
		_rooms.insert(1, _own)
	_rooms.resize(mini(_rooms.size(), MOST_ROOMS))
	_refresh()


func set_connected(on: bool) -> void:
	if on != _connected:
		_connected = on
		_refresh()
		_refresh_people()


func _refresh() -> void:
	here.text = room_name(_current)
	Widgets.clear(room_list)
	for urn: String in _rooms:
		var b := _w.state(room_name(urn), func() -> void: _join.call(urn), "Join this room" if urn != _current else "Press to join it anew")
		var in_it: bool = urn == _current
		var where: String = "Not connected"
		if _connected:
			where = "You are here" if _known else "No answer yet"
		b.show_value(where if in_it else "Join →", in_it and _connected and _known)
		room_list.add_child(b)
	_w.update_arrows.call_deferred()


## Why the room cannot be entered from this headset, or "" when nothing bars it.
func set_barred(why: String) -> void:
	if why != _barred:
		_barred = why
		_refresh_people()


## `names` as "Ada, in a headset"; the wearer is not among them. Not `known`: the room has not said.
func set_people(names: Array, known: bool = true) -> void:
	_people = names
	if known != _known:
		_known = known
		_refresh()
	_refresh_people()


func _refresh_people() -> void:
	var text: String = "Here with you: %s" % "; ".join(PackedStringArray(_people.slice(0, MOST_NAMES)))
	if _people.size() > MOST_NAMES:
		text += " and %d more" % (_people.size() - MOST_NAMES)
	if not _connected:
		text = "Not connected, so nobody can be seen."
	elif _barred != "" and _people.is_empty():
		text = _barred
	elif _people.is_empty():
		text = "Nobody else is here." if _known else "The room does not answer, so others may be here unseen. Reconnect under Settings › Server."
	if people.text != text:
		people.text = text


func current_name() -> String:
	return room_name(_current)
