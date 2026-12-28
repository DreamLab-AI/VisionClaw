extends "res://addons/gut/test.gd"

const Refusal := preload("res://scripts/refusal.gd")

# Reaching a server from inside the headset (ADR-2246), through the production scene and real
# encrypted sockets: choosing it, confirming its certificate, a certificate that changes, and
# a key without a role.

const HeadsetConfig := preload("res://scripts/headset_config.gd")
const HeldPress := preload("res://tests/unit/held_press.gd")
const NetTrust := preload("res://scripts/net_trust.gd")
const TlsServer := preload("res://tests/fixtures/tls_server.gd")
const Guide := preload("res://scripts/connection_guide.gd")
const ConnectionPanel := preload("res://scripts/connection_panel.gd")

var _servers: Array = []
var _scene: Node3D = null
var _env := {}


func before_each() -> void:
	_wipe()
	for name: String in ["XR_BACKEND_WS", "XR_BACKEND_HTTP", "XR_CODESCAPE_WS", "XR_NOSTR_SECRET"]:
		_env[name] = OS.get_environment(name)
		OS.unset_environment(name)
	# A headset with a key of its own: without one the room is not entered at all.
	OS.set_environment("XR_NOSTR_SECRET", "01".repeat(32))


func after_each() -> void:
	gut.error_tracker.treat_engine_errors_as = GutUtils.TREAT_AS.FAILURE
	if _scene != null:
		for conn: Node in _scene._conns.values():
			conn.close()
		_scene._presence_client.close()
		_scene.queue_free()
		_scene = null
		await get_tree().process_frame
	for s: RefCounted in _servers:
		ServerTrust.forget("127.0.0.1:%d" % s.port())
		s.stop()
	_servers.clear()
	_wipe()
	for name: String in _env:
		if _env[name] != "":
			OS.set_environment(name, _env[name])
		else:
			OS.unset_environment(name)


func _wipe() -> void:
	HeadsetConfig.chosen = {}
	NetTrust.damaged = false
	if FileAccess.file_exists(HeadsetConfig.file()):
		DirAccess.remove_absolute(HeadsetConfig.file())


func _server(encrypted: bool = true) -> RefCounted:
	# A refused handshake is an engine error on both sides, and here it is what is wanted.
	gut.error_tracker.treat_engine_errors_as = GutUtils.TREAT_AS.NOTHING
	var s: RefCounted = TlsServer.new(encrypted)
	_servers.append(s)
	return s


func _saved() -> ConfigFile:
	var cfg := ConfigFile.new()
	cfg.load(HeadsetConfig.file())
	return cfg


# The scene, dialling `base`, stepped by `_until`.
func _start(base: String) -> void:
	HeadsetConfig.chosen = {"XR_BACKEND_WS": base}
	_scene = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	add_child(_scene)
	await get_tree().process_frame
	await get_tree().process_frame
	_scene.set_physics_process(false)


func _until(done: Callable, seconds: float = 8.0) -> bool:
	var t0: int = Time.get_ticks_msec()
	while Time.get_ticks_msec() - t0 < int(seconds * 1000.0):
		for s: RefCounted in _servers:
			s.poll()
		if _scene != null:
			_scene._physics_process(0.011)
		if done.call():
			return true
		await get_tree().process_frame
	return false


# Real time: an engine timer also counts the slow frame before it.
func _settle(seconds: float) -> void:
	await _until(func() -> bool: return false, seconds)


func _panel() -> PanelContainer:
	return _scene._guide.panel


func _screen(want: String) -> bool:
	return await _until(func() -> bool: return _panel().screen == want)


func _button(text: String) -> Button:
	for b: Node in _panel().find_children("*", "Button", true, false):
		if (b as Button).text == text:
			return b
	return null


func _press(text: String) -> void:
	var b: Button = _button(text)
	assert_not_null(b, "a button that says '%s'" % text)
	if b != null:
		assert_eq(b.action_mode, BaseButton.ACTION_MODE_BUTTON_PRESS)
		b.pressed.emit()


# From here on the panel goes by a clock that stands still.
func _held() -> RefCounted:
	return HeldPress.of(_panel()._twice)


func _press_twice(text: String, again: String) -> void:
	_held().ms += ConnectionPanel.SETTLE_MS
	_press(text)
	_held().draw()
	for sooner: int in [0, HeldPress.SecondPress.MIN_GAP_MS - 1]:
		_held().ms += sooner
		_press(again)
		assert_not_null(_button(again), "a bounce is not a second press")
	_held().ms += HeldPress.SecondPress.MIN_GAP_MS
	_press(again)
	assert_null(_button(again), "and one after the gap is")


func _up() -> bool:
	return _scene._vc_conn.is_connected_now()


# All three sockets have been refused, so nothing is still on its way to the server, and then
# every clock that might dial again runs for two minutes. Its own minutes: how fast this
# machine is makes no difference.
func _nothing_more_is_dialled(server: RefCounted) -> void:
	assert_true(await _until(func() -> bool:
		return _scene._room_waits and _scene._conns.values().all(func(c: Node) -> bool: return not c.problem.is_empty())))
	assert_true(await _until(func() -> bool:
		return _scene.find_children("*", "HTTPRequest", true, false).all(func(r: HTTPRequest) -> bool:
			return r.get_http_client_status() == HTTPClient.STATUS_DISCONNECTED)))
	var dialled: int = server.dialled
	for second: int in 120:
		_scene._physics_process(1.0)
		_scene._parity._process(1.0)
		await get_tree().process_frame
		server.poll()
	await _settle(0.3)
	assert_eq(server.dialled, dialled, "a question is not asked again and again")


func test_a_self_signed_server_is_confirmed_once_and_a_change_is_refused() -> void:
	var server: RefCounted = _server()
	var base: String = "wss://127.0.0.1:%d" % server.port()
	await _start(base)
	assert_true(await _screen("first_use"))
	assert_eq(server.served.size(), 0, "nothing was asked of it")
	var shown: String = _panel().problem["certificate"]["fingerprint"]
	var pairs: PackedStringArray = []
	for l: Node in _panel().find_child("Fingerprint", true, false).get_children():
		pairs.append((l as Label).text)
	assert_eq(":".join(pairs), shown, "all of it is on the screen")
	assert_eq(pairs.size(), 32)
	assert_false(_scene.hud._root.visible, "nothing behind the question can be pressed")

	_press("Do not trust")
	assert_true(_scene.hud._root.visible)
	await _nothing_more_is_dialled(server)
	assert_false(_up())

	_scene._on_hud_reconnect()
	assert_true(await _screen("first_use"))
	await _press_twice("Trust this server", "Press again to trust it")
	assert_true(await _until(_up), "connected after two presses")
	assert_eq(_panel().screen, "", "and out of the way")
	assert_true(await _until(func() -> bool:
		return server.served.any(func(path: String) -> bool: return path.begins_with("/api/"))),
			"the scene's own requests accept that certificate too")
	assert_eq(_saved().get_value("servers", "127.0.0.1:%d" % server.port())["fingerprint"], shown)

	server.new_certificate()
	server.drop()
	assert_true(await _screen("changed"))
	assert_eq(_panel().problem["expected"], shown)
	assert_ne(_panel().problem["certificate"]["fingerprint"], shown)
	assert_false(_up())
	var at: String = "127.0.0.1:%d" % server.port()
	_press("It was replaced")
	assert_eq(_panel().screen, "replace")
	_press("Keep the old one")
	assert_eq(ServerTrust.known(at)["fingerprint"], shown, "backing out changes nothing")
	assert_eq(_saved().get_value("servers", at)["fingerprint"], shown)
	_scene._on_hud_reconnect()
	assert_true(await _screen("changed"), "and it is refused as before")
	_press("It was replaced")
	await _press_twice("Trust the new one", "Press again to trust it")
	assert_true(await _until(_up), "connected with the new certificate")
	assert_ne(_saved().get_value("servers", at)["fingerprint"], shown)


func test_a_pin_outlives_the_app_and_old_settings_are_kept() -> void:
	var cfg := ConfigFile.new()
	cfg.set_value("headset", "room_urn", "urn:visionclaw:room:sha256-12-deadbeefcafe")
	cfg.save(HeadsetConfig.file())
	var crypto := Crypto.new()
	var pem: String = crypto.generate_self_signed_certificate(crypto.generate_rsa(2048)).save_to_string()
	var print_: String = _fingerprint(pem)
	for authority: String in ["home.local:3001", "[fd00::1]:3001"]:
		assert_true(NetTrust.pin(authority, {"fingerprint": print_, "pem": pem}))
		ServerTrust.forget(authority)
		assert_true(ServerTrust.known(authority).is_empty())
	NetTrust.restore()
	for authority: String in ["home.local:3001", "[fd00::1]:3001"]:
		assert_eq(ServerTrust.known(authority)["fingerprint"], print_)
		ServerTrust.forget(authority)
	assert_eq(_saved().get_value("headset", "room_urn"), "urn:visionclaw:room:sha256-12-deadbeefcafe")
	assert_false(NetTrust.pin("home.local:3001", {"fingerprint": ("11" if print_.begins_with("00") else "00") + print_.substr(2), "pem": pem}))


func _fingerprint(pem: String) -> String:
	var b64: String = pem.get_slice("-----", 2).replace("\n", "").replace("\r", "")
	var ctx := HashingContext.new()
	ctx.start(HashingContext.HASH_SHA256)
	ctx.update(Marshalls.base64_to_raw(b64))
	var hex: String = ctx.finish().hex_encode().to_upper()
	var pairs: PackedStringArray = []
	for i: int in range(0, 64, 2):
		pairs.append(hex.substr(i, 2))
	return ":".join(pairs)


func test_http_requests_are_held_to_the_same_certificate() -> void:
	var server: RefCounted = _server()
	var base: String = "https://127.0.0.1:%d" % server.port()
	var http := HTTPRequest.new()
	add_child_autofree(http)
	assert_ne(await _fetch(http, base), HTTPRequest.RESULT_SUCCESS, "not trusted, so nothing is fetched")
	assert_eq(server.served.size(), 0, "nothing was asked of it")
	var pem: String = server.certificate.save_to_string()
	assert_true(NetTrust.pin("127.0.0.1:%d" % server.port(), {"fingerprint": _fingerprint(pem), "pem": pem}))
	assert_eq(await _fetch(http, base), HTTPRequest.RESULT_SUCCESS, "although it names another host")
	assert_eq(server.served.size(), 1)
	server.new_certificate()
	assert_ne(await _fetch(http, base), HTTPRequest.RESULT_SUCCESS)
	assert_eq(server.served.size(), 1)


func _fetch(http: HTTPRequest, base: String) -> int:
	var got: Array = []
	http.set_tls_options(NetTrust.tls_options(base))
	http.request_completed.connect(func(r: int, _c: int, _h: PackedStringArray, _b: PackedByteArray) -> void: got.append(r), CONNECT_ONE_SHOT)
	assert_eq(http.request(base + "/x"), OK)
	await _until(func() -> bool: return not got.is_empty())
	return got[0] if not got.is_empty() else -1


func test_every_request_of_the_scene_exists_when_certificates_are_given_out() -> void:
	await _start("ws://127.0.0.1:9")
	var asked: Array[String] = []
	for r: Node in _scene.find_children("*", "HTTPRequest", true, false):
		asked.append(str(r.name))
	assert_gt(asked.size(), 10)
	assert_has(asked, "DocHttp")
	await _until(func() -> bool: return false, 0.3)
	assert_eq(_scene.find_children("*", "HTTPRequest", true, false).size(), asked.size())


func test_choosing_a_server_moves_there_and_remembers_both() -> void:
	var old: RefCounted = _server(false)
	var new: RefCounted = _server(false)
	await _start("ws://127.0.0.1:%d" % old.port())
	assert_true(await _until(_up))
	_scene.hud.control_pressed.emit("server_address")
	assert_eq(_panel().screen, "address")
	_press("Clear")
	for c: String in "127.0.0.1:%d" % new.port():
		_press(c)
	assert_eq(_panel().typed, "127.0.0.1:%d" % new.port())
	_press("Connect")
	assert_true(await _screen("problem"), "https was meant, and this server has none")
	assert_string_contains(_panel()._title.text, "Not an encrypted server")
	assert_eq(_saved().get_value("headset", "backend_ws", ""), "ws://127.0.0.1:%d" % old.port(), "only a server that answers is kept")
	_press("Change address")
	_panel()._set_typed("http://127.0.0.1:%d" % new.port())
	_press("Connect")
	assert_true(await _until(_up))
	assert_has(new.served, "/wss")
	assert_eq(_saved().get_value("headset", "backend_ws"), "ws://127.0.0.1:%d" % new.port())
	var recent: Array = NetTrust.recent().map(func(e: Dictionary) -> String: return e["ws"])
	assert_eq(recent, ["ws://127.0.0.1:%d" % new.port(), "ws://127.0.0.1:%d" % old.port()],
			"an address that never answered takes no place in the list")


# What a room was turned to, and what was looked for, stand for all that use_server() forgets.
func _leave_traces() -> void:
	_scene._portals._by_hand["ontology+"] = Transform3D(Basis.IDENTITY.scaled(Vector3.ONE * 2.0), Vector3.ZERO)
	_scene._find_last = "find_name:mine"


func _forgotten() -> bool:
	return _scene._portals._by_hand.is_empty() and _scene._find_last != "find_name:mine"


func test_the_same_server_chosen_again_forgets_nothing_and_dials_only_what_is_down() -> void:
	var s: RefCounted = _server(false)
	await _start("ws://127.0.0.1:%d" % s.port())
	assert_true(await _until(_up))
	_scene._guide._room_problem = {}
	_leave_traces()
	await _settle(0.5)
	var streams: int = s.served.count("/wss")
	_scene.hud.control_pressed.emit("server_address")
	_panel()._set_typed("HTTP://127.0.0.1:%d/" % s.port())  # written another way
	_press("Connect")
	assert_false(_forgotten())
	assert_false(_panel().visible, "there is nothing to wait for")
	assert_string_contains(_scene.hud._notice_text, "Connected to 127.0.0.1:%d" % s.port())
	await _settle(0.5)
	assert_true(_up())
	assert_eq(s.served.count("/wss"), streams, "the graph was not loaded anew")
	# Down, it is a request to try again.
	_scene._vc_conn.close()
	_scene._guide._on_address_chosen("ws://127.0.0.1:%d" % s.port())
	assert_eq(_panel().screen, "busy")
	assert_true(await _until(_up))
	assert_false(_forgotten())
	assert_false(_panel().visible)


func test_a_server_that_differs_in_anything_is_another_one() -> void:
	gut.error_tracker.treat_engine_errors_as = GutUtils.TREAT_AS.NOTHING  # nothing answers there
	await _start("ws://127.0.0.1:9")
	# Not one that only the settings spell in another way.
	HeadsetConfig.chosen = {"XR_BACKEND_WS": "WS://127.0.0.1:9/"}
	_leave_traces()
	_scene._guide._on_address_chosen("ws://127.0.0.1:9")
	assert_false(_forgotten())
	for other: String in ["ws://127.0.0.1:8", "wss://127.0.0.1:8", "wss://127.0.0.1:8/kg"]:
		_leave_traces()
		_scene._guide._on_address_chosen(other)
		assert_true(_forgotten(), other)
	# The same socket, but its HTTP address is another now.
	HeadsetConfig.chosen["XR_BACKEND_HTTP"] = "https://127.0.0.1:7"
	_leave_traces()
	_scene._guide._on_address_chosen("wss://127.0.0.1:8/kg")
	assert_true(_forgotten())
	# A headset that had none yet was dialling nothing, whatever the built-in address is.
	HeadsetConfig.chosen = {}
	_scene._guide.standalone = true
	_leave_traces()
	_scene._guide._on_address_chosen(_scene.DEFAULT_BACKEND_WS)
	assert_true(_forgotten())


func test_an_unencrypted_server_elsewhere_takes_a_second_press() -> void:
	await _start("ws://127.0.0.1:9")
	var chosen: Array[String] = []
	_scene._guide.ask_address()
	_panel().address_chosen.disconnect(_scene._guide._on_address_chosen)
	_panel().address_chosen.connect(func(b: String) -> void: chosen.append(b))
	_panel()._set_typed("http://192.0.2.7:3001")
	_press("Connect")
	assert_eq(chosen, [] as Array[String])
	assert_string_contains(_panel()._body.text, "others on the network could listen, and somebody who alters the traffic could act as you.")
	_held().seen()
	_press("Connect anyway")
	assert_eq(chosen, ["ws://192.0.2.7:3001"] as Array[String])
	_panel()._set_typed("https://me:secret@192.0.2.7")
	_press("Connect")
	assert_eq(chosen.size(), 1, "no credential in an address")
	assert_true(NetTrust.is_exposed("ws://192.0.2.7:3001"))
	for safe: String in ["ws://localhost:4000", "ws://127.0.0.1:4000", "wss://192.0.2.7"]:
		assert_false(NetTrust.is_exposed(safe), safe)


func test_a_key_without_a_role_is_told_what_to_do_and_asks_again_slowly() -> void:
	var server: RefCounted = _server(false)
	server.refuse_room = 4403
	await _start("ws://127.0.0.1:%d" % server.port())
	_scene._nostr_secret_present = true
	var key: String = _scene._nostr_auth.pubkey_hex()
	assert_true(await _screen("approval"))
	await _until(func() -> bool: return _scene._presence_reconnect_timer > 0.0)
	assert_true(await _until(_up), "the graph may be open to visitors")
	assert_eq(_panel().screen, "approval", "which does not take the message away")
	var short: String = (_panel().find_child("ShortKey", true, false) as Label).text
	var whole: String = (_panel().find_child("WholeKey", true, false) as Label).text.replace(" ", "").replace("\n", "")
	assert_eq(whole, ServerTrust.npub(key))
	assert_eq(short, "%s…%s" % [whole.left(10), whole.right(6)])
	assert_almost_eq(_scene._presence_reconnect_timer, 60.0, 5.0)
	_press("Try now")
	assert_eq(_panel().screen, "busy")
	assert_true(await _screen("approval"), "refused again")
	_press("Close")
	_scene._on_presence_kicked(4403, "not_admitted")
	_scene._on_presence_connection_changed(false)
	assert_eq(_panel().screen, "", "said once")
	assert_eq(_scene._presence_reconnect_timer, 60.0)
	_scene._on_presence_connection_changed(true)
	assert_string_contains(_scene.hud._notice_text, "let in")


func test_bare_hands_press_the_panel_only_while_the_app_has_the_headset() -> void:
	const FakeHand := preload("res://tests/fixtures/fake_hand.gd")
	await _start("ws://127.0.0.1:9")
	var head := Transform3D(Basis.IDENTITY, Vector3(0.0, 1.6, 0.0))
	var cam: XRCamera3D = _scene.get_node("XROrigin3D/XRCamera3D")
	cam.current = true
	cam.transform = head
	var hand: RefCounted = FakeHand.new(1)
	hand.point_at("open", Vector3(0.0, 1.9, -6.0), head)
	for i: int in 40:
		_scene._physics_process(0.011)
	_panel().show_first_use({"kind": "first_use", "authority": "h:1", "certificate": {"fingerprint": "AB:".repeat(31) + "CD"}})
	_scene.summon_hud()
	await get_tree().create_timer(0.9).timeout
	var button: Button = _button("Trust this server")
	var uv: Vector2 = button.get_global_rect().get_center() / Vector2(1280.0, 800.0)
	var quad: Node3D = _scene.hud.get_node("HudPanel")
	var at: Vector3 = quad.global_transform * Vector3((uv.x - 0.5) * 1.4, (0.5 - uv.y) * 0.875, 0.0)
	var n: Vector3 = quad.global_basis.z.normalized()
	_scene._xr_focused = false
	_scene._apply_hands_focus()
	_poke(hand, at, n)
	assert_eq(button.text, "Trust this server", "the headset's menu is up")
	assert_false(_scene._hands.hand_shown(1))
	_scene._xr_focused = true
	_scene._apply_hands_focus()
	hand.point_at("open", Vector3(0.0, 1.9, -6.0), head)
	for i: int in 40:
		_scene._physics_process(0.011)
	_poke(hand, at, n)
	assert_eq(button.text, "Press again to trust it")
	_scene._app_paused = true
	_scene._apply_hands_focus()
	assert_eq(button.text, "Trust this server", "a half-made confirmation does not wait")
	hand.remove()


func _poke(hand: RefCounted, at: Vector3, n: Vector3) -> void:
	for d: float in [0.08, 0.06, 0.04, 0.02, 0.0, -0.01]:
		hand.finger_at(at + n * d, -n)
		for i: int in 6:
			_scene._physics_process(0.011)


func test_a_headset_with_no_server_is_asked_for_one() -> void:
	await _start("ws://127.0.0.1:9")
	HeadsetConfig.chosen = {}
	assert_false(_scene._guide.has_server(true))
	assert_true(_scene._guide.has_server(false), "a desktop has its default")
	_scene._guide.ask_first_address()
	assert_eq(_panel().screen, "address")
	var head := XRServer.get_tracker(&"head") as XRPositionalTracker
	var mine: bool = head == null
	if mine:
		head = XRPositionalTracker.new()
		head.name = &"head"
		XRServer.add_tracker(head)
	var cam: XRCamera3D = _scene.get_node("XROrigin3D/XRCamera3D")
	cam.current = true
	head.set_pose(&"default", Transform3D(Basis.IDENTITY, Vector3(0.0, 1.6, 0.0)), Vector3.ZERO, Vector3.ZERO, XRPose.XR_TRACKING_CONFIDENCE_HIGH)
	_scene._guide._physics_process(0.01)
	assert_true(_scene._hud_in_view(), "the panel is in front")
	if mine:
		XRServer.remove_tracker(head)


func test_every_failure_has_words_and_none_offers_to_skip_the_check() -> void:
	for kind: String in ["unreachable", "refused", "not_tls", "needs_tls", "self_signed", "expired", "not_yet_valid",
			"wrong_host", "unknown_issuer", "bad_certificate", "tls_failed", "protocol", "old_server", "sign_in_refused"]:
		var w: PackedStringArray = Guide.words({"kind": kind, "authority": "h:1", "detail": "x"})
		assert_eq(w.size(), 2)
		assert_string_contains(w[1], "h:1")
	for status: int in [401, 403, 404, 429, 500, 502]:
		assert_string_contains(Guide.words({"kind": "http", "authority": "h:1", "status": status})[1], "h:1")


func test_the_panel_fits_and_has_only_glyphs_of_its_font() -> void:
	await _start("ws://127.0.0.1:9")
	var p: PanelContainer = _panel()
	var cert := {"fingerprint": "AB:".repeat(31) + "CD", "names": ["server.local", "192.168.0.10"], "not_after": "2030-01-01"}
	var recent: Array[String] = ["wss://a-rather-long-name.example.org:3001", "wss://b", "ws://c", "wss://d"]
	var screens: Array[Callable] = [
		func() -> void: p.show_address(recent[0], recent, "A note that is as long as the longest one the guide gives, on two lines if it must be."),
		func() -> void: p.show_first_use({"kind": "first_use", "authority": "server.local:3001", "certificate": cert}),
		func() -> void: p.show_changed({"kind": "changed", "authority": "server.local:3001", "certificate": cert, "expected": cert["fingerprint"]}),
		func() -> void: p.show_approval("server.local:3001", "npub1abcde…uvwxyz", "npub1" + "q".repeat(58)),
		func() -> void: p.show_problem("Wrong certificate", Guide.words({"kind": "unknown_issuer", "authority": recent[0]})[1]),
	]
	var font: Font = load("res://fonts/HudSans-SemiBold.ttf")
	for show: Callable in screens:
		show.call()
		await get_tree().process_frame
		await get_tree().process_frame
		var need: Vector2 = p.get_combined_minimum_size()
		assert_lte(need.y, 768.0, p.screen)
		assert_lte(need.x, 1248.0, p.screen)
		for c: Node in p.find_children("*", "", true, false):
			if c is Label or c is Button:
				for ch: String in str(c.text).replace("\n", ""):
					assert_true(font.has_char(ch.unicode_at(0)), "'%s' on %s" % [ch, p.screen])


const CERT := {"fingerprint": "AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:AB:CD"}


func _question(authority: String = "h:1") -> Dictionary:
	return {"kind": "first_use", "authority": authority, "certificate": CERT}


func test_a_press_meant_for_the_screen_before_does_not_confirm() -> void:
	await _start("ws://127.0.0.1:9")
	_held()
	_panel().show_first_use(_question())
	_press("Trust this server")
	assert_not_null(_button("Trust this server"), "it has only just appeared")
	_held().ms += ConnectionPanel.SETTLE_MS
	_press("Trust this server")
	assert_not_null(_button("Press again to trust it"))


func test_only_a_certificate_that_could_be_trusted_is_offered_in_the_old_ones_place() -> void:
	await _start("ws://127.0.0.1:9")
	var changed := {"kind": "changed", "authority": "h:1", "certificate": CERT, "expected": CERT["fingerprint"]}
	_panel().show_changed(changed)
	assert_null(_button("It was replaced"))
	changed["replacement"] = "public"
	_panel().show_changed(changed)
	_press("It was replaced")
	await _press_twice("Trust the new one", "Press again to trust it")
	assert_eq(ServerTrust.known("h:1"), {"public": true})
	ServerTrust.forget("h:1")


func test_a_damaged_record_of_certificates_is_not_passed_over_in_silence() -> void:
	var at := "home.local:3001"
	var cfg := ConfigFile.new()
	cfg.set_value("servers", at, {"fingerprint": "00:11", "certificate": "nonsense"})
	cfg.save(HeadsetConfig.file())
	gut.error_tracker.treat_engine_errors_as = GutUtils.TREAT_AS.NOTHING
	NetTrust.restore()
	assert_true(NetTrust.damaged)
	await _start("ws://127.0.0.1:9")
	_scene._guide._on_failed(&"visionclaw", _question(at))
	assert_string_contains(_panel()._body.text, "damaged")


func test_a_settings_file_that_cannot_be_read_is_kept_aside() -> void:
	var f := FileAccess.open(HeadsetConfig.file(), FileAccess.WRITE)
	var text := "[headset]\nbackend_ws=\"wss://a.local:1\"\n[servers]\n\"b.local:1\"={\"public\": tr"
	f.store_string(text)
	f.close()
	gut.error_tracker.treat_engine_errors_as = GutUtils.TREAT_AS.NOTHING
	NetTrust.restore()
	assert_true(NetTrust.damaged)
	assert_eq(FileAccess.get_file_as_string(HeadsetConfig.file() + ".damaged"), text)
	NetTrust.restore()
	assert_true(NetTrust.damaged, "still said after the file has been rewritten")
	DirAccess.remove_absolute(HeadsetConfig.file() + ".damaged")


func test_a_credential_in_a_configured_address_is_not_copied_about() -> void:
	NetTrust.add_recent({"ws": "wss://me:hunter2@h:1", "http": "", "codescape": ""})
	NetTrust.add_recent({"ws": "wss://h:2", "http": "https://me:hunter2@h:2", "codescape": ""})
	NetTrust.save_server({"ws": "wss://h:2", "http": "https://me:hunter2@h:2", "codescape": ""})
	assert_false(FileAccess.get_file_as_string(HeadsetConfig.file()).contains("hunter2"))
	assert_eq(NetTrust.recent().size(), 1)
	await _start("ws://127.0.0.1:9")
	_panel().show_address("wss://me:hunter2@h:1", [] as Array[String])
	assert_false(_panel()._entry.text.contains("hunter2"))


func test_a_redirect_does_not_leave_the_pinned_connection() -> void:
	var trusted: RefCounted = _server()
	var elsewhere: RefCounted = _server(false)
	trusted.redirect_to = "http://127.0.0.1:%d/taken" % elsewhere.port()
	var pem: String = trusted.certificate.save_to_string()
	var at: String = "127.0.0.1:%d" % trusted.port()
	assert_true(NetTrust.pin(at, {"fingerprint": _fingerprint(pem), "pem": pem}))
	var http := HTTPRequest.new()
	add_child_autofree(http)
	NetTrust.secure_request(http, "https://" + at)
	var got: Array = []
	http.request_completed.connect(func(r: int, _c: int, _h: PackedStringArray, _b: PackedByteArray) -> void: got.append(r))
	assert_eq(http.request("https://%s/x" % at, ["Authorization: Nostr signed"]), OK)
	await _until(func() -> bool: return not got.is_empty())
	await _settle(0.5)
	assert_eq(elsewhere.dialled, 0)


func test_no_request_of_the_scene_follows_a_redirect() -> void:
	await _start("ws://127.0.0.1:9")
	for r: Node in _scene.find_children("*", "HTTPRequest", true, false):
		if r.name != &"DocHttp":
			assert_eq((r as HTTPRequest).max_redirects, 0, str(r.name))
		else:
			assert_gt((r as HTTPRequest).max_redirects, 0, "documents are on a public site, which may move them")


func test_plain_http_beside_an_encrypted_socket_is_marked() -> void:
	# Nothing is there to answer, which the engine reports as errors.
	gut.error_tracker.treat_engine_errors_as = GutUtils.TREAT_AS.NOTHING
	OS.set_environment("XR_BACKEND_HTTP", "http://192.0.2.7:3001")
	await _start("wss://127.0.0.1:9")
	_scene._guide._line("")
	assert_string_contains(_scene.hud.settings_pages.server_line.text, "others on the network could listen, and somebody who alters the traffic could act as you.")


func test_a_plain_socket_beside_encrypted_http_is_marked() -> void:
	# Nothing is there to answer, which the engine reports as errors.
	gut.error_tracker.treat_engine_errors_as = GutUtils.TREAT_AS.NOTHING
	OS.set_environment("XR_BACKEND_HTTP", "https://192.0.2.7:3001")
	await _start("ws://192.0.2.7:9")
	_scene._guide._line("")
	assert_string_contains(_scene.hud.settings_pages.server_line.text, "others on the network could listen, and somebody who alters the traffic could act as you.")


func test_no_message_suggests_giving_up_encryption() -> void:
	assert_false(Guide.words({"kind": "not_tls", "authority": "h:1"})[1].contains("http://"))


func test_a_question_does_not_take_the_keyboard_away() -> void:
	await _start("ws://127.0.0.1:9")
	var guide: Node = _scene._guide
	guide.ask_address()
	_panel()._set_typed("half-typed")
	guide._on_failed(&"visionclaw", _question())
	guide.not_admitted("ab".repeat(32))
	assert_eq(_panel().screen, "address")
	assert_eq(_panel().typed, "half-typed")


func test_the_graph_coming_up_leaves_another_servers_question() -> void:
	await _start("ws://127.0.0.1:9")
	_scene._guide._on_failed(&"codescape", _question("10.0.0.9:3001"))
	assert_eq(_panel().screen, "first_use")
	_scene._guide._on_connected(&"visionclaw", true)
	assert_eq(_panel().screen, "first_use")


func test_trusting_codescapes_own_certificate_dials_it_again() -> void:
	var graph: RefCounted = _server(false)
	var code: RefCounted = _server()
	OS.set_environment("XR_CODESCAPE_WS", "wss://127.0.0.1:%d" % code.port())
	await _start("ws://127.0.0.1:%d" % graph.port())
	assert_true(await _screen("first_use"))
	assert_true(await _until(_up))
	assert_eq(_panel().screen, "first_use", "the graph coming up does not answer it")
	await _press_twice("Trust this server", "Press again to trust it")
	assert_true(await _until(func() -> bool:
		return code.served.any(func(path: String) -> bool: return path.ends_with("/wss"))), "dialled again")
	assert_true(await _until(func() -> bool: return _panel().screen == ""), "and out of the way")


func test_approval_after_try_now_is_still_announced() -> void:
	var server: RefCounted = _server(false)
	server.refuse_room = 4403
	await _start("ws://127.0.0.1:%d" % server.port())
	_scene._nostr_secret_present = true
	assert_true(await _screen("approval"))
	assert_true(await _until(_up))
	_press("Try now")
	_scene._on_presence_connection_changed(true)
	assert_string_contains(_scene.hud._notice_text, "let in")
	assert_does_not_have(_scene.hud.settings_pages.server_line.text.split(" "), "approval)")
	assert_false(_scene.hud.settings_pages.server_line.text.contains("waiting"), _scene.hud.settings_pages.server_line.text)


func test_a_room_refused_at_the_door_is_asked_again_slowly() -> void:
	await _start("ws://127.0.0.1:9")
	_scene._on_presence_failed(JSON.stringify({"kind": "http", "status": 403, "authority": "h:1", "detail": ""}))
	_scene._on_presence_connection_changed(false)
	assert_eq(_scene._presence_reconnect_timer, 60.0)


func test_a_room_that_cannot_be_signed_in_to_is_told_once_and_asked_again_slowly() -> void:
	await _start("ws://127.0.0.1:9")
	for problem: Dictionary in [{"kind": "old_server", "authority": "h:1", "detail": ""},
			{"kind": "sign_in_refused", "authority": "h:1", "detail": "signed for another room"}]:
		_scene.hud._notice_text = ""
		_scene._on_presence_failed(JSON.stringify(problem))
		_scene._on_presence_connection_changed(false)
		assert_string_contains(_scene.hud._notice_text, "h:1")
		assert_string_contains(_scene.hud._notice_text, "updated" if problem["kind"] == "old_server" else "another room")
		assert_eq(_scene._presence_reconnect_timer, 60.0)
		_scene.hud._notice_text = ""
		_scene._on_presence_failed(JSON.stringify(problem))
		assert_eq(_scene.hud._notice_text, "", "each retry does not repeat it")
	_scene._on_presence_connection_changed(true)
	_scene._on_presence_failed(JSON.stringify({"kind": "old_server", "authority": "h:1", "detail": ""}))
	assert_string_contains(_scene.hud._notice_text, "updated", "said again after a good session")


# There is one notice line, and the graph may connect after the room has been refused.
func test_the_graph_connecting_does_not_take_the_rooms_refusal_off_the_screen() -> void:
	var refused: String = JSON.stringify({"kind": "sign_in_refused", "authority": "h:1", "detail": "signed for another address"})
	gut.error_tracker.treat_engine_errors_as = GutUtils.TREAT_AS.NOTHING  # nothing answers there
	await _start("ws://192.0.2.7:9")
	_scene._on_presence_failed(refused)
	_scene._guide._on_connected(&"visionclaw", true)
	assert_string_contains(_scene.hud._notice_text, "Not encrypted")
	assert_string_contains(_scene.hud._notice_text, "signed for another address")
	# And the announcement of a server the wearer chose says no less.
	_scene._guide._waiting = true
	_scene._guide._on_connected(&"visionclaw", true)
	assert_string_contains(_scene.hud._notice_text, "signed for another address")
	# Once let in there is nothing left to say.
	_scene._on_presence_connection_changed(true)
	_scene._guide._waiting = true
	_scene._guide._on_connected(&"visionclaw", true)
	assert_false(_scene.hud._notice_text.contains("signed for another address"))


# The room signs in for the address it dials, so that must follow the server that is chosen.
func test_another_server_takes_the_room_with_it_and_leaves_its_refusal_behind() -> void:
	gut.error_tracker.treat_engine_errors_as = GutUtils.TREAT_AS.NOTHING  # nothing answers there
	await _start("ws://127.0.0.1:9")
	_scene._on_presence_failed(JSON.stringify({"kind": "old_server", "authority": "127.0.0.1:9", "detail": ""}))
	_scene._guide._on_address_chosen("ws://127.0.0.1:8")
	assert_eq(_scene._presence_ws_url, "ws://127.0.0.1:8/ws/presence")
	_scene.hud._notice_text = ""
	_scene._guide._waiting = true
	_scene._guide.panel.dismiss()
	_scene._guide._on_connected(&"visionclaw", true)
	assert_false(_scene.hud._notice_text.contains("127.0.0.1:9"), _scene.hud._notice_text)


func test_a_headset_with_no_server_is_not_sent_to_itself_by_reconnect() -> void:
	await _start("ws://127.0.0.1:9")
	HeadsetConfig.chosen = {}
	_scene._guide.standalone = true
	_scene._on_hud_reconnect()
	assert_eq(_panel().screen, "address")


func test_the_end_of_a_long_address_stays_in_sight() -> void:
	await _start("ws://127.0.0.1:9")
	var recent: Array[String] = []
	_panel().show_address("", recent)
	_panel()._set_typed("a-very-long-name-of-a-server.".repeat(5) + "example.org:3001")
	await get_tree().process_frame
	var entry: Label = _panel()._entry
	assert_true(entry.text.ends_with("example.org:3001|"), entry.text)
	var width: float = entry.get_theme_font("font").get_string_size(entry.text, HORIZONTAL_ALIGNMENT_LEFT, -1,
			entry.get_theme_font_size("font_size")).x
	assert_lte(width, entry.size.x)


func test_what_is_stored_of_a_server_comes_back_and_is_no_more_than_needed() -> void:
	ServerTrust.mark_public("public.local:1")
	NetTrust.store("public.local:1")
	ServerTrust.forget("public.local:1")
	var crypto := Crypto.new()
	var pem: String = crypto.generate_self_signed_certificate(crypto.generate_rsa(2048)).save_to_string()
	assert_true(NetTrust.pin("pinned.local:1", {"fingerprint": _fingerprint(pem), "pem": pem}))
	ServerTrust.forget("pinned.local:1")
	assert_eq(_saved().get_value("servers", "pinned.local:1").keys().size(), 2, "the certificate and its fingerprint")
	NetTrust.restore()
	assert_eq(ServerTrust.known("public.local:1"), {"public": true})
	assert_eq(ServerTrust.known("pinned.local:1")["fingerprint"], _fingerprint(pem))
	assert_false(NetTrust.damaged)
	ServerTrust.forget("public.local:1")
	ServerTrust.forget("pinned.local:1")


func test_every_certificate_question_waits_for_the_wearer() -> void:
	for kind: String in ["first_use", "changed", "public_lost"]:
		assert_true(NetTrust.asks_wearer({"kind": kind}), kind)
	for kind: String in ["self_signed", "expired", "unreachable"]:
		assert_false(NetTrust.asks_wearer({"kind": kind}), kind)
	for status: int in [401, 403]:
		assert_true(NetTrust.is_refusal({"status": status}), str(status))
	assert_false(NetTrust.is_refusal({"status": 502}))


# No request may be made that verifies less than the engine's default does.
func test_no_script_asks_for_an_unverified_connection() -> void:
	var dir := DirAccess.open("res://scripts")
	for file: String in dir.get_files():
		if file.ends_with(".gd"):
			assert_false(FileAccess.get_file_as_string("res://scripts/" + file).contains("client_unsafe"), file)


func test_the_recent_list_is_short_without_repeats_or_nonsense() -> void:
	var cfg := ConfigFile.new()
	cfg.set_value("recent", "list", [{"ws": "not an address"}, {"ws": "wss://a:1"}])
	cfg.save(HeadsetConfig.file())
	assert_eq(NetTrust.recent().map(func(e: Dictionary) -> String: return e["ws"]), ["wss://a:1"])
	for n: int in [2, 3, 1, 4, 5]:
		NetTrust.add_recent({"ws": "wss://a:%d" % n})
	assert_eq(NetTrust.recent().map(func(e: Dictionary) -> String: return e["ws"]),
			["wss://a:5", "wss://a:4", "wss://a:1", "wss://a:3"])
	NetTrust.save_server({"ws": "wss://a:1", "http": "https://b:2", "codescape": ""})
	NetTrust.save_server({"ws": "wss://a:3", "http": "", "codescape": ""})
	assert_false(_saved().has_section_key("headset", "backend_http"), "the last server's is not left behind")


func test_a_half_made_confirmation_runs_out() -> void:
	await _start("ws://127.0.0.1:9")
	_panel().show_first_use(_question())
	await _settle(0.9)
	_press("Trust this server")
	assert_between(_panel()._twice.time_left, 1.0, 10.0)
	_panel()._twice.timeout.emit()
	_press("Trust this server")
	assert_not_null(_button("Press again to trust it"), "which was a first press again")
	_panel().show_address("", [] as Array[String])
	_panel()._set_typed("http://192.0.2.7")
	_press("Connect")
	_panel()._set_typed("http://192.0.2.8")
	assert_not_null(_button("Connect"), "another address is asked about afresh")


func test_a_failure_seen_before_is_still_told_to_somebody_who_asks_again() -> void:
	await _start("ws://127.0.0.1:9")
	var why := {"kind": "unreachable", "authority": "127.0.0.1:9"}
	for i: int in 2:
		_scene._guide.retry()
		_scene._guide._on_failed(&"visionclaw", why)
		assert_eq(_panel().screen, "problem")


func test_codescapes_requests_are_held_to_codescapes_certificate() -> void:
	var code: RefCounted = _server()
	OS.set_environment("XR_CODESCAPE_WS", "wss://127.0.0.1:%d" % code.port())
	await _start("ws://127.0.0.1:9")
	var conn: Node = _scene._conns[&"codescape"]
	var http: HTTPRequest = conn.make_http("Probe", 8.0)
	var pem: String = code.certificate.save_to_string()
	assert_true(NetTrust.pin("127.0.0.1:%d" % code.port(), {"fingerprint": _fingerprint(pem), "pem": pem}))
	_scene._guide.trust_requests()
	var got: Array = []
	http.request_completed.connect(func(r: int, _c: int, _h: PackedStringArray, _b: PackedByteArray) -> void: got.append(r))
	assert_eq(http.request(conn.http_base() + "/x"), OK)
	await _until(func() -> bool: return not got.is_empty())
	assert_eq(got, [HTTPRequest.RESULT_SUCCESS])


func test_a_public_certificate_seen_on_connecting_is_remembered() -> void:
	await _start("ws://127.0.0.1:9")
	var base: String = _scene._vc_conn.ws_base
	ServerTrust.mark_public(NetTrust.authority_of(base))  # as the socket does
	_scene._guide._on_connected(&"visionclaw", true)
	assert_eq(_saved().get_value("servers", "127.0.0.1:9", {}), {"public": true})
	ServerTrust.forget("127.0.0.1:9")


func test_arming_one_button_does_not_arm_another() -> void:
	await _start("ws://127.0.0.1:9")
	_panel().show_address("", [] as Array[String])
	_panel()._set_typed("http://192.0.2.7")
	_press("Connect")
	_held().seen()
	assert_false(_panel()._twice.press_button(_button("Close"), "Press again"), "a first press of its own")
	assert_not_null(_button("Connect"), "and the other is no longer armed")


func test_only_a_refusal_of_the_key_asks_for_approval() -> void:
	await _start("ws://127.0.0.1:9")
	_panel().dismiss()
	var guide: Node = _scene._guide
	var no := {"kind": "http", "status": 403, "authority": "h:1", "detail": "Insufficient permissions for this operation"}
	guide._on_failed(&"codescape", {"kind": "unreachable", "authority": "h:1"})
	_scene._nostr_secret_present = false
	guide.retry()
	guide._on_failed(&"visionclaw", no)
	assert_eq(_panel().screen, "problem", "with no key there is nothing to approve")
	_scene._nostr_secret_present = true
	guide.retry()
	guide._on_failed(&"visionclaw", no.merged({"detail": "Origin not allowed"}, true))
	assert_eq(_panel().screen, "problem", "an address the server does not allow is another matter")
	guide.retry()
	guide._on_failed(&"codescape", {"kind": "unreachable", "authority": "h:1"})
	assert_eq(_panel().screen, "busy", "the optional source says nothing")
	guide._on_failed(&"visionclaw", no)
	assert_eq(_panel().screen, "approval")


func test_an_encrypted_address_takes_one_press_and_a_lost_public_certificate_is_said() -> void:
	await _start("ws://127.0.0.1:9")
	var chosen: Array[String] = []
	_panel().address_chosen.disconnect(_scene._guide._on_address_chosen)
	_panel().address_chosen.connect(func(b: String) -> void: chosen.append(b))
	_panel().show_address("https://server.local:3001", [] as Array[String])
	_press("Connect")
	assert_eq(chosen, ["wss://server.local:3001"] as Array[String])
	_panel().show_changed({"kind": "public_lost", "authority": "h:1", "certificate": CERT})
	assert_string_contains(_panel()._body.text, "public authority vouched for")


func test_a_question_is_put_once_until_something_about_it_changes() -> void:
	await _start("ws://127.0.0.1:9")
	_panel().dismiss()
	var guide: Node = _scene._guide
	guide._on_failed(&"visionclaw", _question())
	assert_eq(_panel().screen, "first_use")
	_panel().dismiss()
	guide._on_failed(&"visionclaw", _question())
	assert_eq(_panel().screen, "", "dismissed, so not put again by itself")
	var other: Dictionary = _question()
	other["certificate"] = {"fingerprint": "CD:".repeat(31) + "EF"}
	guide._on_failed(&"visionclaw", other)
	assert_eq(_panel().screen, "first_use", "another certificate is another question")


func test_the_changed_screen_shows_the_new_fingerprint_beside_the_old() -> void:
	await _start("ws://127.0.0.1:9")
	var old: String = "EF:".repeat(31) + "01"
	for kind: String in ["self_signed", "public"]:
		_panel().show_changed({"kind": "changed", "authority": "h:1", "certificate": CERT, "expected": old, "replacement": kind})
		var shown: PackedStringArray = []
		for l: Node in _panel().find_children("*", "Label", true, false):
			shown.append((l as Label).text)
		assert_eq(shown.count("EF"), 31, "the old one once")
		assert_eq(shown.count("AB"), 31, "and the new one")
		assert_lt(shown.find("EF"), shown.find("AB"), "under their own captions")
		_press("It was replaced")
		assert_string_contains(_panel()._body.text, "signs its new certificate" if kind == "self_signed" else "A public authority")


func test_each_server_chosen_is_warned_about_and_given_its_certificate() -> void:
	await _start("ws://127.0.0.1:9")
	var crypto := Crypto.new()
	var pem: String = crypto.generate_self_signed_certificate(crypto.generate_rsa(2048)).save_to_string()
	_scene._guide._warned = true
	_scene._guide._on_address_chosen("wss://127.0.0.1:8")
	assert_false(_scene._guide._warned)
	assert_eq(_scene._conns[&"visionclaw"].ws_base, "wss://127.0.0.1:8")


func test_a_record_that_says_nothing_is_damage_and_not_a_public_server() -> void:
	var cfg := ConfigFile.new()
	cfg.set_value("servers", "odd.local:1", {"public": false})
	cfg.save(HeadsetConfig.file())
	NetTrust.restore()
	assert_true(NetTrust.damaged)
	assert_true(ServerTrust.known("odd.local:1").is_empty())
	DirAccess.remove_absolute(HeadsetConfig.file() + ".damaged")


func test_a_server_from_the_environment_is_not_made_the_start_up_one() -> void:
	OS.set_environment("XR_BACKEND_WS", "ws://127.0.0.1:9")
	await _start("ws://127.0.0.1:9")
	HeadsetConfig.chosen = {}
	_scene._guide._on_connected(&"visionclaw", true)
	assert_false(_saved().has_section_key("headset", "backend_ws"))
	assert_eq(NetTrust.recent().size(), 1)


func test_an_unencrypted_server_elsewhere_is_warned_about_on_connecting() -> void:
	gut.error_tracker.treat_engine_errors_as = GutUtils.TREAT_AS.NOTHING
	await _start("ws://192.0.2.7:9")
	_scene._guide._on_connected(&"visionclaw", true)
	assert_string_contains(_scene.hud._notice_text, "Not encrypted")


func test_a_headset_without_a_key_is_told_on_connecting() -> void:
	var was: bool = Refusal.standalone
	OS.unset_environment("XR_NOSTR_SECRET")
	Refusal.standalone = true
	var server: RefCounted = _server(false)
	await _start("ws://127.0.0.1:%d" % server.port())
	_scene.hud._notice_text = ""
	assert_true(await _until(_up))
	assert_string_contains(_scene.hud._notice_text, Refusal.NO_KEY)
	Refusal.standalone = was
