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

## node id → its name: pins of this session the server has acknowledged.
var pinned: Dictionary = {}

var _scene: Node3D = null
var _asked: Dictionary = {}        # node id → when the server's answer is overdue (msec)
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
		var pin := {"slot": "left", "label": "Unpin\nfor everyone" if pinned.has(id) else "Pin here\nfor everyone",
				"action": ("unpin:%d" if pinned.has(id) else "pin:%d") % id}
		if _asked.has(id):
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
	if not _scene._binary_client.send_node_pin(id, pin):
		_scene.hud.flash_notice("Not connected, so nothing was %s." % ("pinned" if pin else "unpinned"))
		return
	_asked[id] = Time.get_ticks_msec() + ANSWER_MS


## `nodePinAck` or `nodeUnpinAck`.
func answered(id: int, pin: bool) -> void:
	var here: bool = _asked.erase(id)
	if pin:
		pinned[id] = str(_scene._binary_client.label_of(id))
	else:
		pinned.erase(id)
	if here:
		_scene._say_of_node("%s is %s, for everyone." % [_called(id), "pinned where it is" if pin else "no longer pinned"], 4.0)


## `layoutWriteRefused`: the wearer's role does not allow it. The server says this once only.
func refused(id: int, message: String) -> void:
	if _asked.erase(id):
		_refused = message


## A request without an answer is given up aloud.
func step() -> void:
	if _asked.is_empty():
		return
	for id: int in _asked.keys():
		if Time.get_ticks_msec() > int(_asked[id]):
			_asked.erase(id)
			_scene._say_of_node(_refused if _refused != "" else \
					"The server did not answer, so %s may not be pinned or unpinned. Try again." % _called(id))


## A new topology: a number that now means another node was not pinned.
func keep_known() -> void:
	_asked.clear()
	for id: int in pinned.keys():
		if str(_scene._binary_client.label_of(id)) != pinned[id]:
			pinned.erase(id)


## A new connection: another server's ids, or another role, perhaps.
func reset() -> void:
	pinned.clear()
	_asked.clear()
	_refused = ""


func _called(id: int) -> String:
	var label: String = str(_scene._binary_client.label_of(id))
	return "“%s”" % (label if label.length() <= 40 else label.left(39) + "…") if label != "" else "That node"
