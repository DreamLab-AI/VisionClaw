extends Node

## The page card: a node's narrativegoldmine page, opened by a double-click on the node or from
## its menu.

const NG_PAGE_BASE: String = "https://narrativegoldmine.com/api/pages/"
const DOC_TIMEOUT_SEC: float = 10.0
const SCROLL_STEP: int = 140
const HINT_META: StringName = &"hint"

var title: String = ""

var _hud: Node = null
var _panel: PanelContainer = null
var _title: Label = null
var _scroll: ScrollContainer = null
var _text: RichTextLabel = null
var _http: HTTPRequest = null


func setup(hud: Node, panel: PanelContainer, http: HTTPRequest) -> void:
	_hud = hud
	_panel = panel
	_http = http
	_title = panel.get_node("DVBox/DHeader/DocTitle")
	_scroll = panel.get_node("DVBox/DocScroll")
	_text = panel.get_node("DVBox/DocScroll/DocText")
	for spec: Array in [["DVBox/DHeader/CloseDocButton", "Close the page card", close],
			["DVBox/DScroll/ScrollUpButton", "Scroll the page up", func() -> void: _scroll.scroll_vertical -= SCROLL_STEP],
			["DVBox/DScroll/ScrollDownButton", "Scroll the page down", func() -> void: _scroll.scroll_vertical += SCROLL_STEP]]:
		var b: Button = panel.get_node(spec[0])
		b.set_meta(HINT_META, spec[1])
		b.pressed.connect(spec[2])
	_http.request_completed.connect(_on_completed)
	_http.timeout = DOC_TIMEOUT_SEC


## Fetches the page of `slug`; `called` is the node's name, shown meanwhile.
func open(called: String, slug: String) -> void:
	title = called
	_panel.visible = true
	_hud._refresh_overlay_shield()
	_title.text = called
	_text.text = "[i]Loading…[/i]"
	_scroll.scroll_vertical = 0
	_http.cancel_request()
	if _http.request("%s%s.json" % [NG_PAGE_BASE, slug.uri_encode()]) != OK:
		_text.text = "The page service could not be reached. Close this and try again later."


func close() -> void:
	_panel.visible = false
	_hud._refresh_overlay_shield()


func _on_completed(result: int, response_code: int, _headers: PackedStringArray, body: PackedByteArray) -> void:
	if result != HTTPRequest.RESULT_SUCCESS:
		_text.text = "The page service could not be reached. Close this and try again later."
		return
	var parsed: Variant = JSON.parse_string(body.get_string_from_utf8()) if response_code >= 200 and response_code < 300 else null
	_text.text = render_ng_card(title, parsed) if parsed is Dictionary else "This node has no page."


## Pure builder: narrativegoldmine page Dictionary → BBCode card. Total — never
## errors on missing/oddly-typed fields; unknown sections are skipped.
func render_ng_card(fallback_title: String, data: Dictionary) -> String:
	var lines: Array = []
	var title: String = _dict_str(data, "title", fallback_title)
	lines.append("[font_size=34][b]%s[/b][/font_size]" % _bb(title))
	var sub: Array = []
	var domain := _dict_str(data, "domain", "")
	if domain != "":
		sub.append(domain)
	var entity := _dict_str(data, "entityType", "")
	if entity != "":
		sub.append(entity)
	var maturity := _dict_str(data, "maturity", "")
	if maturity != "":
		sub.append(maturity)
	if data.has("qualityScore") and (data["qualityScore"] is float or data["qualityScore"] is int):
		sub.append("quality %.2f" % float(data["qualityScore"]))
	if not sub.is_empty():
		lines.append("[color=#8fa6c8]%s[/color]" % _bb(" · ".join(sub)))
	var definition := _dict_str(data, "definition", "")
	if definition != "":
		lines.append("")
		lines.append(_bb(definition))
	var rels: Array = _rel_lines(data.get("relationships", []))
	if not rels.is_empty():
		lines.append("")
		lines.append("[b]Relationships[/b]")
		for r: String in rels:
			lines.append("  • %s" % _bb(r))
	var wl: Array = _link_chips(data.get("wikilinks", []), 10)
	var bl: Array = _link_chips(data.get("backlinks", []), 10)
	if not wl.is_empty() or not bl.is_empty():
		lines.append("")
		lines.append("[b]Links[/b]")
		if not wl.is_empty():
			lines.append("[color=#7fd0ff]→[/color] " + " ".join(wl))
		if not bl.is_empty():
			lines.append("[color=#c8a0ff]←[/color] " + " ".join(bl))
	return "\n".join(lines)


func _link_chips(arr: Variant, cap: int) -> Array:
	var out: Array = []
	if not (arr is Array):
		return out
	var items: Array = arr
	var n: int = items.size()
	var shown: int = mini(n, cap)
	for i: int in range(shown):
		var name := _any_name(items[i])
		if name != "":
			out.append("[color=#cfe3ff]%s[/color]" % _bb(name))
	if n > cap:
		out.append("[i]+%d more[/i]" % (n - cap))
	return out


func _rel_lines(arr: Variant) -> Array:
	var out: Array = []
	if not (arr is Array):
		return out
	var items: Array = arr
	for i: int in range(mini(items.size(), 15)):
		var it: Variant = items[i]
		if it is String:
			if it != "":
				out.append(it)
		elif it is Dictionary:
			var pred := _dict_str(it, "predicate", _dict_str(it, "relation", _dict_str(it, "type", "")))
			var tgt := _dict_str(it, "target", _dict_str(it, "object", _dict_str(it, "value", "")))
			if pred != "" and tgt != "":
				out.append("%s → %s" % [pred, tgt])
			elif tgt != "":
				out.append(tgt)
			elif pred != "":
				out.append(pred)
	return out


func _any_name(v: Variant) -> String:
	if v is String:
		return v
	if v is Dictionary:
		return _dict_str(v, "title", _dict_str(v, "label", _dict_str(v, "slug", "")))
	return ""


func _dict_str(d: Dictionary, key: String, fallback: String) -> String:
	if d.has(key) and d[key] is String:
		return d[key]
	return fallback


# Escape BBCode-significant '[' so page content can't inject tags.
func _bb(s: String) -> String:
	return s.replace("[", "[lb]")
