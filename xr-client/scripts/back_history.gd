extends RefCounted

## Where the wearer was before each thing that moved them or the view, for Back. Each entry holds
## what was done, the rig's place, and the ring of boxes as it stood.

const MOST := 12

var _entries: Array[Dictionary] = []


func push(what: String, origin: Transform3D, ring: Dictionary, manual: bool, entered: StringName) -> void:
	_entries.append({"what": what, "origin": origin, "ring": ring, "manual": manual, "entered": entered})
	if _entries.size() > MOST:
		_entries.pop_front()


## The last entry, or {}. One made inside a space the wearer has since left is no way back.
func last(entered_now: StringName) -> Dictionary:
	while not _entries.is_empty():
		var e: Dictionary = _entries.back()
		if e["entered"] in [&"", entered_now]:
			return e
		_entries.pop_back()
	return {}


func pop() -> void:
	_entries.pop_back()


func size() -> int:
	return _entries.size()


func clear() -> void:
	_entries.clear()
