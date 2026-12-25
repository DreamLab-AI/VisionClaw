extends RefCounted

## What can be done with one node: the wheel that opens on it, and pins. Every action has its
## place on the wheel (radial_menu.gd SLOTS) and keeps it; one that means nothing for this kind
## of node leaves its place empty, and one that cannot be had now says why.
##
## A pin holds a node where it is for everybody and stays on the server. The server names no pins
## to anyone who asks, so this headset knows only those set from here since it connected.

const BackendCaps := preload("res://scripts/backend_caps.gd")
const AGENT_CLASS := 2
const ANSWER_MS := 8000
## What `requires` says when the wearer's role, or the server as a whole, allows no pin.
const ROLE_NEEDS := ["editor", "writable_server"]

## page → the number it has now: pins of this session the server has acknowledged. The server keeps
## a pin on its page when a new graph gives the page another number, so they are kept by page here.
var pinned: Dictionary = {}

var _scene: Node3D = null
# The number a request was sent with, which the answer repeats → {page, pin, due}: `due` is when
# the answer is overdue (msec), INF once it has been. A late answer still counts, unless the number
# has been asked about again. `earlier` is the opposite request, if one was still out when this one
# was sent.
var _asked: Dictionary = {}
var _refused: String = ""          # the server told this wearer once that pins are not theirs to set


func setup(scene: Node3D) -> void:
	_scene = scene


## The wheel for node `id`. `relations` is null until they have been read.
func items(id: int, relations: Variant) -> Array:
	var agent: bool = _scene._binary_client.class_of(id) == AGENT_CLASS
	var out: Array = []
	if not agent:
		out.append({"slot": "top", "label": "Open page", "action": "open_page:%d" % id})
	out.append({"slot": "upper_right", "label": "Go there", "action": "teleport:%d" % id})
	var rel := {"slot": "lower_right", "label": "Relations", "action": "relations:%d" % id}
	if relations == null:
		rel["why"] = "reading…"
	elif relations is String:
		rel["why"] = relations
	elif (relations as Array).is_empty():
		rel["why"] = "none"
	else:
		rel["label"] = "Relations\n%d kind%s" % [relations.size(), "" if relations.size() == 1 else "s"]
	out.append(rel)
	out.append({"slot": "bottom", "label": "Close", "action": "close"})
	var marked: bool = _scene._query.is_marked(id)
	out.append({"slot": "lower_left", "label": "Unmark\nfor query" if marked else "Mark\nfor query",
			"action": ("qb_unmark:%d" if marked else "qb_mark:%d") % id})
	if not agent:
		var page: String = _page(id)
		var pin := {"slot": "left", "label": "Unpin\nfor everyone" if pinned.has(page) else "Pin here\nfor everyone",
				"action": ("unpin:%d" if pinned.has(page) else "pin:%d") % id}
		if _asked.values().any(func(a: Dictionary) -> bool: return a["page"] == page and a["due"] != INF):
			pin["why"] = "asking…"
		elif _refused != "":
			pin["why"] = "not your role"
		out.append(pin)
		out.append({"slot": "upper_left", "label": "Arrange\nround it, for all", "action": "radial_ego",
				"again": _before_all})
	return out


# What the place says before the second press; "" where one press is enough. Asked at the press,
# because people come and go while the wheel is open.
func _before_all() -> String:
	match _scene.hud.company():
		"":
			return ""
		"for everyone":
			return "Press again:\nfor everyone"
	return "Again? Others\nmay be here"


## Asks the server to pin node `id` where it is, or to let it go. It counts only when the server
## has said so (`answered`).
func ask(id: int, pin: bool) -> void:
	if not _scene._gate_for_volume(_scene._volume_of_node(id), BackendCaps.PIN, "pins"):
		return
	# The answer names only the number, so two pages do not wait under one.
	if _asked.has(id) and _asked[id]["page"] != _page(id) and _asked[id]["due"] != INF:
		_scene.hud.flash_notice("The server has not yet answered about another page, so this one has to wait. Try again in a moment.")
		return
	if not _scene._binary_client.send_node_pin(id, pin):
		_scene.hud.flash_notice("Not connected, so nothing was %s." % ("pinned" if pin else "unpinned"))
		return
	var about := {"page": _page(id), "pin": pin, "due": Time.get_ticks_msec() + ANSWER_MS}
	var last: Dictionary = _asked.get(id, {})
	if last.has("pin"):
		about["earlier"] = last if last["pin"] != pin else last.get("earlier", {})
	_asked[id] = about


## `nodePinAck` or `nodeUnpinAck`.
func answered(id: int, pin: bool) -> void:
	if not _waits(id, pin):
		# What was asked last may still be refused, and then this holds.
		var earlier: Dictionary = _take_earlier(id, pin)
		if not earlier.is_empty():
			_note(earlier["page"], id, pin)
		return
	var about: Dictionary = _asked[id]
	_asked.erase(id)
	var now: int = _note(about["page"], id, pin)
	if now != -1:
		_scene._say_of_node("%s is %s, for everyone." % [_called(now), "pinned where it is" if pin else "no longer pinned"], 4.0)


## `layoutWriteRefused` for a pin or unpin. What is known of the pin stays: `page_in_graph` is said
## of a page that has gone, but also while the server is busy with the graph, and a page that has
## gone loses its pin with the next topology (`keep_known`).
func refused(id: int, why: Dictionary) -> void:
	var pin: bool = why.get("action") == "nodePin"
	if not _waits(id, pin):
		_take_earlier(id, pin)
		return
	var earlier: Dictionary = _asked[id].get("earlier", {})
	_asked.erase(id)
	if not earlier.is_empty():
		earlier["due"] = INF             # its answer may still come, and counts
		_asked[id] = earlier
	if why.get("requires") in ROLE_NEEDS:
		var said: String = str(why.get("message", ""))
		_refused = said if said != "" else "Your role does not allow this."


# Takes note that the server has pinned or unpinned `page`, and gives its number now, or -1.
func _note(page: String, id: int, pin: bool) -> int:
	var now: int = _number_of(page, id)
	if pin and now != -1:
		pinned[page] = now
	else:
		pinned.erase(page)
	return now


# The earlier, opposite request for number `id` that this is the answer to, which is then over; or {}.
func _take_earlier(id: int, pin: bool) -> Dictionary:
	var earlier: Dictionary = _asked.get(id, {}).get("earlier", {})
	if earlier.is_empty() or earlier["pin"] != pin:
		return {}
	_asked[id].erase("earlier")
	return earlier


# Whether a request of this kind is out for number `id`. The answer to an earlier one of the other
# kind says nothing about it.
func _waits(id: int, pin: bool) -> bool:
	return _asked.has(id) and _asked[id]["pin"] == pin


## A request without an answer is given up aloud.
func step() -> void:
	if _asked.is_empty():
		return
	for id: int in _asked.keys():
		if Time.get_ticks_msec() > _asked[id]["due"]:
			_asked[id]["due"] = INF
			var now: int = _number_of(_asked[id]["page"], id)
			if now != -1:  # nothing names a page that has gone
				_scene._say_of_node(_refused if _refused != "" else \
						"The server did not answer, so %s may not be pinned or unpinned. Try again." % _called(now))


## A new topology: a pinned page may have another number, or be gone, which ends its pin.
func keep_known() -> void:
	for page: String in pinned.keys():
		pinned[page] = _number_of(page, pinned[page])
		if pinned[page] == -1:
			pinned.erase(page)


## A new connection: another server's ids, or another role, perhaps.
func reset() -> void:
	pinned.clear()
	_asked.clear()
	_refused = ""


# What node `id` stands for: its page, or for a node without one its number and name.
func _page(id: int) -> String:
	var ref: Dictionary = _scene._node_ref(id)
	return ref["meta"] if ref["meta"] != "" else "%d %s" % [id, ref["label"]]


# The number `page` has now, `last` having been the latest known; -1 if it is not in the graph.
func _number_of(page: String, last: int) -> int:
	if _page(last) == page:
		return last
	var client: RefCounted = _scene._binary_client
	return client.node_of_page(page) if client.has_method("node_of_page") else -1


func _called(id: int) -> String:
	var label: String = str(_scene._binary_client.label_of(id))
	return "“%s”" % (label if label.length() <= 40 else label.left(39) + "…") if label != "" else "That node"
