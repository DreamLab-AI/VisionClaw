extends Node

## Leads the wearer to a server (ADR-2246): which one, whether to trust it, and what to do
## when it does not let them in. GraphScene dials and reports here; this decides what the
## connection panel shows, stores the outcome, and keeps the scene's HTTP requests to the
## same certificates as its sockets.
##
## The panel opens by itself only for a question (a certificate, an approval, a headset with
## no server yet) or for the answer to something done on it. Any other fault is a line on the
## server line, as a server that is merely down must not cover the panel.

const HeadsetConfig := preload("res://scripts/headset_config.gd")
const Refusal := preload("res://scripts/refusal.gd")
const NetTrust := preload("res://scripts/net_trust.gd")
const ConnectionPanel := preload("res://scripts/connection_panel.gd")

var panel: PanelContainer = null
var _scene: Node3D = null
var _hud: Node3D = null
# Set while the wearer waits for an attempt they asked for on the panel.
var _waiting: bool = false
# The room has refused this key and not yet let it in.
var _awaiting_approval: bool = false
## A headset on its own, with no desktop's default to fall back on.
var standalone: bool = OS.has_feature("android")
# The question last put, so that a repeat of it does not open the panel again.
var _asked: String = ""
# Why the room last could not be reached: each retry does not repeat it, and a refused
# sign-in stays said while another notice takes its place.
var _room_problem: Dictionary = {}
var _warned: bool = false
# Bring the panel in front once the head is tracked: a new headset has nothing else to show.
var _place_panel: bool = false


func setup(scene: Node3D, hud: Node3D) -> void:
	_scene = scene
	_hud = hud
	if hud == null or not hud.has_method("add_overlay"):
		return
	panel = ConnectionPanel.new()
	hud.add_overlay(panel)
	panel.address_chosen.connect(_on_address_chosen)
	panel.trusted.connect(_on_trusted)
	panel.replaced.connect(_on_replaced)
	panel.retry_pressed.connect(retry)
	panel.closed.connect(_close)
	for conn: Node in scene._conns.values():
		conn.failed.connect(_on_failed)
		conn.connected_changed.connect(_on_connected)


## Whether there is a server to dial. A headset on its own that was never given one is asked
## for it instead of dialling itself.
func has_server(alone: bool = standalone) -> bool:
	return not alone or HeadsetConfig.value("XR_BACKEND_WS") != ""


func ask_address(note: String = "") -> void:
	if panel == null:
		return
	var recent: Array[String] = []
	for e: Dictionary in NetTrust.recent():
		recent.append(str(e["ws"]))
	if note == "" and OS.get_environment("XR_BACKEND_WS") != "":
		note = "This app was started with a server address. What you choose here lasts until it is closed."
	panel.show_address(HeadsetConfig.value("XR_BACKEND_WS"), recent, note)
	_opened()


## Asks for the first server, in front of the wearer.
func ask_first_address() -> void:
	ask_address("Welcome. This headset needs the address of a VisionClaw server, for example https://server.local:3001")
	_place_panel = true


func _physics_process(_delta: float) -> void:
	if not _place_panel:
		return
	var head := XRServer.get_tracker(&"head") as XRPositionalTracker
	var pose: XRPose = head.get_pose(&"default") if head != null else null
	if pose != null and pose.has_tracking_data:
		_place_panel = false
		_scene.summon_hud()


## The headset's menu is up or the app is paused: a half-made confirmation is off.
func focus_lost() -> void:
	if panel != null:
		panel.disarm()


## The wearer asked for another try: a question already put may be put again.
func asked_again() -> void:
	_asked = ""


## Dial again now, after the wearer asked for it.
func retry() -> void:
	_waiting = true
	_asked = ""
	panel.show_busy(_authority())
	_opened()
	_scene.redial()


## The room refused this headset's key: it has no role on the server.
func not_admitted(pubkey_hex: String) -> void:
	_waiting = false
	_line("waiting for approval")
	# The server was reached and is the right one: come back to it next time.
	_keep()
	_awaiting_approval = true
	if panel == null or _typing() or not _ask("approval " + pubkey_hex):
		return
	panel.show_approval(_authority(), ServerTrust.short_npub(pubkey_hex), ServerTrust.npub(pubkey_hex))
	_opened("This headset needs approval")


## The room let this headset in.
func admitted() -> void:
	_room_problem = {}
	if _awaiting_approval:
		_awaiting_approval = false
		_asked = ""
		_line("")
		_hud.flash_notice("You have been let in.", 8.0)
	if panel != null and (panel.screen == "approval" or (panel.screen == "busy" and _graph_up())):
		_close()


## The room could not be reached, although the graph may be.
func room_failed(problem: Dictionary) -> void:
	if _waiting and panel != null and _graph_up():
		_waiting = false
		var says: PackedStringArray = words(problem)
		panel.show_problem(says[0], says[1])
	elif NetTrust.refuses_sign_in(problem) and str(_room_problem) != str(problem):
		_hud.flash_notice(_cannot_see(problem), 12.0)
	_room_problem = problem


## Gives every HTTP request of the scene the certificate its server must show.
func trust_requests() -> void:
	for r: Node in _scene.find_children("*", "HTTPRequest", true, false):
		# Documents come from a public site, not from this server.
		if r.name == &"DocHttp":
			continue
		var owner_conn: Node = r.get_parent()
		var base: String = owner_conn.http_base() if owner_conn in _scene._conns.values() else _scene._http_base()
		NetTrust.secure_request(r as HTTPRequest, base)


# --- what the connections say ----------------------------------------------------------

func _on_connected(conn_id: StringName, up: bool) -> void:
	if not up:
		return
	var base: String = _scene._conns[conn_id].ws_base
	NetTrust.store(NetTrust.authority_of(base))  # it may have shown a public certificate
	# Another server's question is not answered by this one coming up.
	var question: bool = panel != null and panel.screen in ["first_use", "changed", "replace"] \
			and str(panel.problem.get("authority", "")) == NetTrust.authority_of(base)
	if conn_id != &"visionclaw":
		if question or (panel != null and panel.screen == "busy" and _graph_up()):
			_close()
		return
	if not _awaiting_approval:
		_line("")
		_asked = ""
	_keep()
	if question or (panel != null and panel.screen in ["busy", "problem"]):
		_close()
	# There is one notice line: what it says of the room goes with what it says of the graph.
	var room: String = _cannot_see(_room_problem)
	if Refusal.wearer_must_hear() and not _scene._nostr_secret_present:
		room = Refusal.key_notice()  # "Connected" alone would hide that nothing can be changed
		_waiting = false
		_hud.flash_notice(room, 30.0)
	elif exposed() and not _warned:
		_warned = true
		var warning: String = NetTrust.EXPOSED + " Use https if the server offers it."
		_hud.flash_notice((warning + " " + room).strip_edges(), 12.0)
	elif _waiting:
		if room == "":
			_hud.flash_notice("Connected to %s" % _authority(), 6.0)
		else:
			_hud.flash_notice("Connected to %s. %s" % [_authority(), room], 12.0)
	_waiting = false


func _on_failed(conn_id: StringName, problem: Dictionary) -> void:
	var question: bool = NetTrust.asks_wearer(problem)
	# Codescape is optional, so only a certificate of its own is worth a question.
	if conn_id != &"visionclaw" and not question:
		return
	if int(problem.get("status", 0)) == 403 and str(problem.get("detail", "")).contains("permission") \
			and _scene._nostr_secret_present:
		not_admitted(str(_scene._nostr_auth.pubkey_hex()))
		return
	var says: PackedStringArray = words(problem)
	if conn_id == &"visionclaw":
		_line(says[0].to_lower())
	# Nothing takes the keyboard away from somebody typing another address.
	if panel == null or _typing():
		return
	if question:
		var cert: Dictionary = problem.get("certificate", {})
		if not _ask("%s %s %s" % [problem["kind"], problem["authority"], cert.get("fingerprint", "")]) and not _waiting:
			return
		_waiting = false
		if str(problem["kind"]) == "first_use":
			panel.show_first_use(problem.merged({"damaged": NetTrust.damaged}))
			_opened("Is this your server?")
		else:
			panel.show_changed(problem)
			_opened("The server's certificate has changed")
	elif _waiting or (standalone and _ask("problem " + str(problem.get("kind", "")))):
		_waiting = false
		panel.show_problem(says[0], says[1])
		_opened("Not connected")


## A title and an explanation for a failure (rust/src/secure.rs `ProblemKind`).
static func words(problem: Dictionary) -> PackedStringArray:
	var at: String = str(problem.get("authority", "the server"))
	var cert: Dictionary = problem.get("certificate", {})
	match str(problem.get("kind", "")):
		"unreachable":
			return ["Cannot be reached", "Nothing answers at %s. Check the address, that the server is on, and that this headset is on the same network." % at]
		"refused":
			return ["Nothing listens there", "%s is there, but nothing answers on that port. Check the port, and that the server has started." % at]
		"not_tls":
			return ["Not an encrypted server", "%s does not answer with encryption. Check the port and the address." % at]
		"needs_tls":
			return ["Use https", "%s accepts encrypted connections only. Begin the address with https://" % at]
		"first_use":
			return ["Certificate not confirmed", ""]
		"changed", "public_lost":
			return ["Certificate changed", ""]
		"self_signed":
			return ["Wrong certificate", "%s signs its own certificate. That can be confirmed only for a server on your own network, reached by its number there or by a local name such as server.local." % at]
		"expired":
			return ["Certificate expired", "The certificate of %s ran out on %s. It must be renewed on the server. Check this headset's date as well." % [at, cert.get("not_after", "")]]
		"not_yet_valid":
			return ["Certificate not valid yet", "The certificate of %s is for a later date. Check the date of this headset and of the server." % at]
		"wrong_host":
			var names: Array = cert.get("names", [])
			return ["Wrong certificate", "%s shows a certificate for another name: %s. Use that name, or check the address." % [at, ", ".join(names.slice(0, 4))]]
		"unknown_issuer":
			return ["Wrong certificate", "The certificate of %s was issued by somebody this headset does not know. Use a certificate from a public authority, or one that the server signs itself." % at]
		"bad_certificate", "tls_failed":
			return ["No safe connection", "%s and this headset could not agree on encryption: %s. The server's owner must look at its certificate and encryption settings." % [at, problem.get("detail", "")]]
		"http":
			match int(problem.get("status", 0)):
				401:
					return ["Sign-in refused", "%s did not accept this headset's signature. Check that the headset's date and time are right." % at]
				403:
					if str(problem.get("detail", "")).contains("Origin"):
						return ["Refused", "%s does not accept visitors under this address. Its owner must add the address to the allowed origins." % at]
					return ["Refused", "%s refused this headset: %s. Ask the server's owner to let it in." % [at, problem.get("detail", "")]]
				404, 502, 503, 504:
					return ["VisionClaw is not there", "%s answers, but VisionClaw does not (HTTP %d). It may still be starting, or the address may need a path." % [at, int(problem["status"])]]
				429:
					return ["Too many tries", "%s asks to wait. The headset will try again by itself." % at]
			return ["Refused", "%s answered with HTTP %d. Check the address, or try again later." % [at, int(problem.get("status", 0))]]
		"old_server":
			return ["Server too old", "The server at %s must be updated: it asks for a signature that would also open rooms on other servers." % at]
		"sign_in_refused":
			return ["Sign-in to the room refused", "%s did not take this headset's signature: %s. Check this headset's date and time, then reconnect." % [at, problem.get("detail", "")]]
	return ["Not connected", "%s does not answer as VisionClaw does: %s. Check the address." % [at, problem.get("detail", "")]]


# --- what the wearer decides --------------------------------------------------------------

func _on_address_chosen(base: String) -> void:
	if base == "":
		ask_address()
		return
	var server := {"ws": base, "http": "", "codescape": ""}
	for e: Dictionary in NetTrust.recent():
		if NetTrust.authority_of(str(e["ws"])) == NetTrust.authority_of(base) and str(e["ws"]) == base:
			server = e  # with whatever else was set for it
	var before: Array[String] = _addresses() if has_server() else ([] as Array[String])
	HeadsetConfig.chosen = {
		"XR_BACKEND_WS": base,
		"XR_BACKEND_HTTP": str(server.get("http", "")),
		"XR_CODESCAPE_WS": str(server.get("codescape", "")),
	}
	if before == _addresses():
		_same_server()
		return
	_waiting = true
	_asked = ""
	_room_problem = {}
	_awaiting_approval = false
	_warned = false
	_line("")
	panel.show_busy(_authority())
	_scene.use_server()
	trust_requests()


# Where everything goes, however it was written.
func _addresses() -> Array[String]:
	var out: Array[String] = []
	for url: String in [_scene._vc_base(), _scene._cs_base(), _scene._vc_conn.http_base()]:
		out.append(str(ServerTrust.read_address(url).get("base", url)))
	return out


# The server in use was chosen again: nothing of it is forgotten, and only what is down is dialled.
func _same_server() -> void:
	if not _graph_up() or _awaiting_approval or not _room_problem.is_empty():
		retry()
		return
	for conn: Node in _scene._conns.values():
		conn.resume()
	_keep()
	_close()
	_hud.flash_notice("Connected to %s" % _authority(), 6.0)


func _on_trusted(problem: Dictionary) -> void:
	if not NetTrust.pin(str(problem["authority"]), problem.get("certificate", {})):
		panel.show_problem("Wrong certificate", "The certificate could not be stored, so it is not trusted. Free some space on the headset, then try again.")
		return
	trust_requests()
	retry()


# The wearer confirmed the certificate that came in the old one's place.
func _on_replaced(problem: Dictionary) -> void:
	if str(problem.get("replacement", "")) != "public":
		_on_trusted(problem)
		return
	# Verified as any public server is from now on, and a self-signed one is asked about.
	ServerTrust.mark_public(str(problem["authority"]))
	NetTrust.store(str(problem["authority"]))
	trust_requests()
	retry()


func _close() -> void:
	_waiting = false
	panel.dismiss()
	_hud._refresh_overlay_shield()


# --- small things -----------------------------------------------------------------------

# What a refused sign-in to the room means for the wearer, or "" for any other fault.
static func _cannot_see(problem: Dictionary) -> String:
	return "You cannot see others here. " + words(problem)[1] if NetTrust.refuses_sign_in(problem) else ""


## Whether anything sent to the server in use can be read on the way: a socket, or the HTTP
## address beside it, which may be set on its own.
func exposed() -> bool:
	return _scene._conns.values().any(func(c: Node) -> bool:
		return NetTrust.is_exposed(c.ws_base) or NetTrust.is_exposed(c.http_base()))

func _server() -> Dictionary:
	return {
		"ws": HeadsetConfig.value("XR_BACKEND_WS"),
		"http": HeadsetConfig.value("XR_BACKEND_HTTP"),
		"codescape": HeadsetConfig.value("XR_CODESCAPE_WS"),
	}


# The server in use has answered: remember it, and start with it next time if it was chosen here.
func _keep() -> void:
	var server: Dictionary = _server()
	if server["ws"] == "":
		return
	NetTrust.add_recent(server)
	if HeadsetConfig.chosen.has("XR_BACKEND_WS") and OS.get_environment("XR_BACKEND_WS") == "":
		NetTrust.save_server(server)


func _authority() -> String:
	return NetTrust.authority_of(_scene._vc_conn.ws_base)


# True the first time in a row that `question` comes up.
func _ask(question: String) -> bool:
	var fresh: bool = question != _asked
	_asked = question
	return fresh


func _graph_up() -> bool:
	return _scene._vc_conn.is_connected_now()


# The wearer is on the address screen of their own accord.
func _typing() -> bool:
	return not _waiting and panel.screen == "address"


func _line(text: String) -> void:
	if _hud != null and _hud.has_method("set_server_line"):
		_hud.set_server_line(text if text != "" else (NetTrust.EXPOSED if exposed() else ""))


func _opened(cue: String = "") -> void:
	_hud._refresh_overlay_shield()
	if cue != "":
		_scene._cue_hud(cue)
