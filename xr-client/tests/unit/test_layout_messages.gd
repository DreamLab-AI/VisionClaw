extends "res://addons/gut/test.gd"

# What the client really sends for a drag and a pin, read at the other end of its socket. The
# functions that word the messages have tests of their own in binary_protocol.rs; this holds the
# client to them.

const NODE := 7

var _server: TCPServer
var _peer: WebSocketPeer
var _client: RefCounted


func before_each() -> void:
	_server = TCPServer.new()
	assert_eq(_server.listen(0, "127.0.0.1"), OK)
	_peer = WebSocketPeer.new()
	_peer.supported_protocols = ["visionclaw"]
	_client = BinaryProtocolClient.create()
	_client.connect_to_url("ws://127.0.0.1:%d" % _server.get_local_port(), "")
	var open := func() -> bool:
		if _server.is_connection_available():
			_peer.accept_stream(_server.take_connection())
		return _peer.get_ready_state() == WebSocketPeer.STATE_OPEN
	assert_true(await _until(open), "connected")


func after_each() -> void:
	_client.close()
	_peer.close()
	_server.stop()


# Ten seconds and some hundred turns, so that one long stall does not use up the wait.
func _until(done: Callable) -> bool:
	var t0: int = Time.get_ticks_msec()
	var turns: int = 0
	while turns < 300 or Time.get_ticks_msec() - t0 < 10000:
		turns += 1
		_peer.poll()
		_client.poll()
		if done.call():
			return true
		await get_tree().process_frame
	return false


# A graph in which NODE stands for `page`.
func _load(page: String) -> void:
	_client.ingest_text(JSON.stringify({"type": "initialGraphLoad", "edges": [],
			"nodes": [{"id": NODE, "label": "A title", "metadata_id": page, "node_type": "page"}]}))
	_client.poll()
	assert_eq(_client.meta_id_of(NODE), page, "precondition")


# The next message about a node; the client's own greetings are passed over.
func _next() -> Dictionary:
	var got: Array[Dictionary] = []
	var arrived := func() -> bool:
		while got.is_empty() and _peer.get_available_packet_count() > 0:
			var said: Variant = JSON.parse_string(_peer.get_packet().get_string_from_utf8())
			if said is Dictionary and str(said.get("type", "")).begins_with("node"):
				got.append(said)
		return not got.is_empty()
	assert_true(await _until(arrived), "a message came")
	return got[0] if not got.is_empty() else {}


func test_a_drag_names_the_page_it_began_with() -> void:
	_load("Gate")
	_client.send_drag_start(NODE, Vector3(1, 2, 3))
	assert_eq(await _next(), {"type": "nodeDragStart", "data": {"nodeId": 7.0, "metadataId": "Gate", "position": {"x": 1.0, "y": 2.0, "z": 3.0}}})
	_load("Wall")                        # the number goes to another page, the node still in the hand
	_client.send_drag_update(NODE, Vector3(4, 5, 6))
	assert_eq(await _next(), {"type": "nodeDragUpdate", "data": {"nodeId": 7.0, "metadataId": "Gate", "position": {"x": 4.0, "y": 5.0, "z": 6.0}}})
	_client.send_drag_end(NODE)
	assert_eq(await _next(), {"type": "nodeDragEnd", "data": {"nodeId": 7.0, "metadataId": "Gate"}})
	_client.send_drag_start(NODE, Vector3.ZERO)
	assert_eq((await _next())["data"]["metadataId"], "Wall", "a new drag, a new page")


func test_a_pin_and_an_unpin_name_the_page() -> void:
	_load("Gate")
	var frame := StreamPeerBuffer.new()  # one position record of protocol 3
	frame.put_u8(3)
	frame.put_u32(NODE)
	for v: float in [1.0, 2.0, 3.0, 0.0, 0.0, 0.0, 0.0]:
		frame.put_float(v)
	frame.put_32(-1)
	frame.put_u32(0)
	frame.put_float(0.0)
	frame.put_u32(0)
	frame.put_float(0.0)
	_client.ingest(frame.data_array)
	assert_true(_client.send_node_pin(NODE, true))
	var pin: Dictionary = await _next()
	assert_eq([pin["type"], pin["data"]["nodeId"], pin["data"]["metadataId"]], ["nodePin", 7.0, "Gate"])
	assert_eq(pin["data"]["position"], {"x": 1.0, "y": 2.0, "z": 3.0}, "where it is drawn")
	assert_true(_client.send_node_pin(NODE, false))
	assert_eq(await _next(), {"type": "nodeUnpin", "data": {"nodeId": 7.0, "metadataId": "Gate"}})
