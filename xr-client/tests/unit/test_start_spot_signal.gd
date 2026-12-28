extends "res://addons/gut/test.gd"

# The scene hears the real presence client say that the list is complete: a server on this machine
# speaks the handshake, and the signals go to the production scene.

var _server := TCPServer.new()
var _peer: WebSocketPeer = null


func after_each() -> void:
	_server.stop()
	_peer = null


func _member(digit: String, local_id: int) -> Dictionary:
	return {"did": "did:nostr:" + digit.repeat(64), "display_name": "member " + digit,
			"model_uri": null, "local_id": local_id}


# Whether to go on waiting: until ten seconds have passed and the other side has had a few
# hundred turns, so that one long stall does not use up the wait.
func _patience() -> Callable:
	var t0: int = Time.get_ticks_msec()
	var turns: Array[int] = [0]
	return func() -> bool:
		turns[0] += 1
		return turns[0] <= 300 or Time.get_ticks_msec() - t0 < 10000


# Serves one session: challenge, then `joined` with one member, then one who comes later.
func _serve(scene: Node3D) -> void:
	_peer = null
	var greeted: bool = false
	var more := _patience()
	while more.call():
		if _peer == null and _server.is_connection_available():
			_peer = WebSocketPeer.new()
			_peer.accept_stream(_server.take_connection())
		if _peer != null:
			_peer.poll()
			if _peer.get_ready_state() == WebSocketPeer.STATE_OPEN:
				if not greeted:
					greeted = true
					_peer.send_text(JSON.stringify({"type": "challenge", "nonce": "ab".repeat(32), "ts": 1, "sign_in": "nip98"}))
				elif _peer.get_available_packet_count() > 0:
					_peer.get_packet()
					_peer.send_text(JSON.stringify({"type": "joined",
							"room_id": "urn:visionclaw:room:sha256-12-deadbeefcafe",
							"avatar_id": "urn:visionclaw:avatar:" + "f".repeat(64),
							"members": [_member("a", 1)]}))
					var late: Dictionary = _member("b", 2)
					late["type"] = "avatar_joined"
					late["avatar_id"] = "urn:visionclaw:avatar:" + "b".repeat(64)
					_peer.send_text(JSON.stringify(late))
					break
		await get_tree().process_frame
	more = _patience()
	while scene._avatars.size() < 2 and more.call():
		_peer.poll()
		scene._presence_client.poll()
		await get_tree().process_frame


func test_only_those_already_there_are_waited_for() -> void:
	var scene: Node3D = load("res://scenes/GraphScene.tscn").instantiate()
	add_child_autofree(scene)
	await get_tree().process_frame
	scene.set_physics_process(false)
	assert_eq(_server.listen(0, "127.0.0.1"), OK)
	var url: String = "ws://127.0.0.1:%d/ws/presence" % _server.get_local_port()
	var order: Array[String] = []
	scene._presence_client.connect("roster_reset", func() -> void: order.append("reset"))
	scene._presence_client.connect("roster_complete", func() -> void: order.append("complete"))
	scene._presence_client.connect("avatar_joined",
			func(_did: String, display_name: String, _id: String) -> void: order.append(display_name))

	scene._presence_client.join(url, "urn:visionclaw:room:sha256-12-deadbeefcafe", "me", "01".repeat(32))
	await _serve(scene)
	assert_eq(order, ["reset", "member a", "complete", "member b"] as Array[String])
	assert_eq(scene._start.state, scene.StartSpot.State.WAITING)
	assert_eq(scene._start.silent(), 1, "the one who came later is not waited for")

	# A second session says it again, and does not reopen a spot already taken.
	scene._start.settle()
	order.clear()
	scene._presence_client.join(url, "urn:visionclaw:room:sha256-12-deadbeefcafe", "me", "01".repeat(32))
	scene._clear_avatars()
	await _serve(scene)
	assert_eq(order, ["reset", "member a", "complete", "member b"] as Array[String])
	assert_eq(scene._start.state, scene.StartSpot.State.SETTLED)
	scene._presence_client.close()
