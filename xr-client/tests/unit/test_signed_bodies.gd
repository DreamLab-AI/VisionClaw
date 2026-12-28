extends GutTest

## Every signed write of the headset names the SHA-256 of the body it is sent with (NIP-98's
## `payload` tag), read at the other end of the wire. The server refuses another body under it
## (src/middleware/signed_body.rs).

const BODY_END := "\r\n\r\n"


# The graph query with one relation in it.
class Query:
	extends "res://scripts/query_builder.gd"
	func is_active() -> bool:
		return true
	func build_pattern_payload(_edges: PackedInt32Array, _types: PackedStringArray, count_only: bool, limit: int) -> Dictionary:
		return {"triples": [["?a", "réfère à", "?b"]], "limit": limit, "countOnly": count_only}


var _scene: Node3D
var _server: TCPServer


func before_each() -> void:
	_server = TCPServer.new()
	assert_eq(_server.listen(0, "127.0.0.1"), OK)
	_scene = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	add_child(_scene)
	await get_tree().process_frame
	_scene.set_physics_process(false)
	_scene.set_process(false)
	for conn: Node in _scene._conns.values():
		conn.close()
	_scene._nostr_auth = NostrAuth.create("01".repeat(32))
	_scene._nostr_secret_present = true
	for conn: Node in _scene._conns.values():
		conn.ws_base = "ws://127.0.0.1:%d" % _server.get_local_port()


func after_each() -> void:
	_scene._presence_client.close()
	_scene.queue_free()
	_server.stop()
	await get_tree().process_frame


# The next request as {line, auth, body}, answered with 200; {} if none comes.
func _next(path: String) -> Dictionary:
	var t0: int = Time.get_ticks_msec()
	var turns: int = 0
	while turns < 300 or Time.get_ticks_msec() - t0 < 10000:
		turns += 1
		await get_tree().process_frame
		if not _server.is_connection_available():
			continue
		var peer: StreamPeerTCP = _server.take_connection()
		var raw := PackedByteArray()
		while turns < 300 or Time.get_ticks_msec() - t0 < 10000:
			turns += 1
			peer.poll()
			if peer.get_available_bytes() > 0:
				raw.append_array(peer.get_data(peer.get_available_bytes())[1])
			var end: int = raw.get_string_from_ascii().find(BODY_END)
			if end >= 0:
				var head := {}
				var lines: PackedStringArray = raw.slice(0, end).get_string_from_ascii().split("\r\n")
				for line: String in lines:
					head[line.get_slice(":", 0).to_lower()] = line.substr(line.find(":") + 1).strip_edges()
				var body: PackedByteArray = raw.slice(end + BODY_END.length())
				if body.size() >= int(head.get("content-length", "0")):
					peer.put_data("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}".to_utf8_buffer())
					if path in lines[0]:
						return {"line": lines[0], "auth": str(head.get("authorization", "")), "body": body}
					break  # one of the scene's own reads
			await get_tree().process_frame
	return {}


func _tags(auth: String) -> Dictionary:
	var event: Dictionary = JSON.parse_string(Marshalls.base64_to_utf8(auth.trim_prefix("Nostr ")))
	var out := {}
	for tag: Array in event["tags"]:
		out[tag[0]] = tag[1]
	return out


func _check(what: String, method: String, path: String) -> void:
	var got: Dictionary = await _next(path)
	assert_false(got.is_empty(), "%s: a request came" % what)
	if got.is_empty():
		return
	assert_string_starts_with(got["line"], method + " ")
	var hash := HashingContext.new()
	hash.start(HashingContext.HASH_SHA256)
	if not (got["body"] as PackedByteArray).is_empty():
		hash.update(got["body"])
	var tags: Dictionary = _tags(got["auth"])
	assert_eq(tags.get("payload", "none"), hash.finish().hex_encode(), what)
	assert_eq(tags["method"], method, what)
	assert_string_ends_with(tags["u"], str(got["line"]).get_slice(" ", 1), what)


func test_every_signed_write_names_its_body() -> void:
	assert_true(_scene._post_layout_mode("force"), "layout mode")
	await _check("layout mode", "POST", "/api/layout/mode")
	_scene._physics_http.cancel_request()
	_scene._physics_pending = false
	assert_true(_scene._post_radial({"mode": "ego", "focusNode": 7, "transitionMs": 800}), "radial")
	await _check("radial", "POST", "/api/layout/radial")
	_scene._physics_http.cancel_request()
	_scene._physics_pending = false
	assert_true(_scene._post_physics_reset(), "reset")
	await _check("reset", "POST", "/api/settings/physics/reset-layout")
	_scene._physics_http.cancel_request()
	_scene._physics_pending = false
	assert_true(_scene._put_physics_body({"repelK": 1.5}), "physics")
	await _check("physics", "PUT", "/api/settings/physics?")
	_scene._radial_vol = &"knowledge"
	_scene._expand_node(7, "out", "réfère à")
	await _check("expand", "POST", "/api/graph/node/7/expand")
	_scene._query = Query.new()
	_scene._send_query_count()
	await _check("query count", "POST", "/api/graph/query/pattern")
	_scene._execute_query()
	await _check("query", "POST", "/api/graph/query/pattern")
	assert_true(_scene._post_demo(true), "demo")
	await _check("demo", "POST", "/api/agents/demo")


func test_a_decision_a_pairing_code_and_a_search_name_their_bodies() -> void:
	var decisions: Object = _scene.hud.decisions
	decisions._nostr_auth = _scene._nostr_auth
	decisions._http_base = _scene._http_base()
	decisions.request_pairing_code()
	await _check("pairing code", "POST", "/device-codes")
	decisions._current_case_id = "case-1"
	decisions._decision_reasoning = "Ça marche – yes"
	decisions._submit_decision("approve")
	await _check("decision", "POST", "/api/broker/cases/case-1/signer-decisions")
	_scene._memory_search.set_http_base(_scene._http_base())
	assert_true(_scene._memory_search.run_text("où est la porte"), "search")
	await _check("search", "POST", "/api/")


func test_a_read_names_no_body() -> void:
	assert_false(_tags(_scene._nostr_auth.nip98_header("http://localhost/x", "GET", "")).has("payload"))


# A write added later is signed with the text it sends, or this says so.
func test_no_script_sends_a_write_signed_without_its_body() -> void:
	var writes := RegEx.create_from_string("(_auth_headers|nip98_header|auth\\.call)\\([^,()]*(\\(\\))?, *\"(POST|PUT|PATCH|DELETE)\" *(\\)|, *\"\")")
	for file: String in DirAccess.get_files_at("res://scripts"):
		if file.ends_with(".gd"):
			assert_null(writes.search(FileAccess.get_file_as_string("res://scripts/" + file)), file)
