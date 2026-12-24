extends RefCounted

## What Back can undo: the wearer's own moves and what they did to the view, the last one first.
## Each entry undoes only what its step changed, and one overtaken by a later change of the same
## thing is dropped: that change is not Back's to undo.

const MOST := 12

var _entries: Array[Dictionary] = []


## `what` was done while in the space `entered` (&"" for none). `undo` takes it back; without one
## the step was entering a space, and leaving it is the way back. `stands` says whether what the
## step did is still so. `node` is the node gone to, if any ({id, label, meta}): its name is not
## part of `what`, since the graph of a later moment may not have it.
func push(what: String, entered: StringName, undo := Callable(), stands := Callable(), node: Dictionary = {}) -> void:
	_entries.append({"what": what, "entered": entered, "undo": undo, "stands": stands, "node": node})
	if _entries.size() > MOST:
		_entries.pop_front()


## The last entry that can still be undone, or {}.
func last(entered_now: StringName) -> Dictionary:
	while not _entries.is_empty():
		var e: Dictionary = _entries.back()
		# One made inside a space the wearer has since left is no way back.
		var good: bool = e["entered"] in [&"", entered_now]
		if not (e["undo"] as Callable).is_valid():
			good = good and entered_now != e["entered"]
		if good and (not (e["stands"] as Callable).is_valid() or bool(e["stands"].call())):
			return e
		_entries.pop_back()
	return {}


func pop() -> void:
	_entries.pop_back()


func size() -> int:
	return _entries.size()


func clear() -> void:
	_entries.clear()
