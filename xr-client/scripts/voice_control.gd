extends Node

## Hold to talk (ADR-2262): hold the control, say one of a few fixed sentences, let go.
##
## The microphone runs only while the control is held, and only once the wearer has turned
## Voice on, which lasts until the app is closed. What was said goes to `/ws/speech` of the
## server the graph comes from; its words come back here and mean something only if
## VoiceGrammar (Rust) knows the sentence. Every command moves the wearer or changes what
## they alone see. Nothing said or heard is logged or stored.
##
## The control is a click of the right thumbstick or trackpad, or the button on the
## Headset page, which a bare hand holds by pinching. The scene calls `interrupt` when it
## loses the wearer's attention; an interrupted press is dropped, never recognised.
##
## While the wearer has muted the microphone (Mute, System › Connection) no press opens it.

const VoiceMic := preload("res://scripts/voice_mic.gd")
const VoiceCard := preload("res://scripts/voice_card.gd")

enum State { OFF, ASKING, CONNECTING, READY, LISTENING, RECOGNISING }

const SPEECH_PATH := "/ws/speech"
## The longest the control may be held. The server's own limit is a little longer.
const HOLD_MAX_SEC := 10.0
## Let go sooner than this, it was a touch and not a word.
const HOLD_MIN_SEC := 0.3
## The server gives up on its recogniser after ten seconds.
const ANSWER_MAX_SEC := 14.0
## A microphone that gives nothing for so long does not work.
const MIC_MAX_SEC := 2.0
const RETRY_MIN_SEC := 2.0
const RETRY_MAX_SEC := 30.0
const STICK_CENTRE := 0.3
const READ_SEC := 6.0
const HELP_SEC := 20.0
const MUTED_TITLE := "Microphone muted"
const MUTED_HELP := "Turn Mute off on System › Connection to be heard."
const CHOICE_DISTANCE_M := 1.0
const CHOICE_RAISE_M := 0.1

var state: State = State.OFF
var mic: RefCounted = VoiceMic.new()
var link: RefCounted = null
var card: Node3D = null

var _scene: Node3D = null
var _hud: Node3D = null
var _was_held: bool = false
var _by_stick: bool = false     # the press that is being listened to
var _held_sec: float = 0.0
var _waited: float = 0.0
var _utterance: int = 0        # 0 until the microphone has given its first samples
var _retry: float = RETRY_MIN_SEC
var _dial_in: float = 0.0      # seconds until the next dial, while CONNECTING
var _dialled: bool = false
# The names on offer: [{id, label}], while the menu that shows them is open.
var _choices: Array[Dictionary] = []
var _case_was: bool = false    # an approval case was open at the last step
var _muted: bool = false


func setup(scene: Node3D, hud: Node3D) -> void:
	_scene = scene
	_hud = hud
	link = VoiceLink.create()
	mic.answered.connect(_on_permission)
	var xr: XRInterface = XRServer.find_interface("OpenXR")
	if xr != null and xr.has_signal("user_presence_changed"):
		xr.connect("user_presence_changed", _on_presence)
	_show_state("Off. The microphone is not in use.")


func _on_presence(worn: bool) -> void:
	if not worn:
		interrupt("The headset was taken off.")


func _notification(what: int) -> void:
	if what == NOTIFICATION_APPLICATION_FOCUS_OUT or what == NOTIFICATION_APPLICATION_PAUSED:
		interrupt("Interrupted.")


func _exit_tree() -> void:
	_drop()
	if link != null:
		link.close()


func is_on() -> bool:
	return state != State.OFF


# --- on and off ------------------------------------------------------------------

func set_on(on: bool) -> void:
	if on == is_on():
		_show_state()
		return
	if not on:
		turn_off("Off. The microphone is not in use.")
		return
	if not _scene._nostr_secret_present:
		_show_state("This headset has no key of its own, so the server cannot know who speaks.")
	elif not _is_private():
		_show_state("Not on this connection: it is not encrypted, so others could listen.")
	elif not mic.granted():
		state = State.ASKING
		_show_state("Allow the microphone in the headset's own question.")
		mic.ask()
	else:
		_begin_connecting()


func _on_permission(granted: bool) -> void:
	# Turned off again while the question was up: the answer changes nothing.
	if state != State.ASKING:
		return
	if granted:
		_begin_connecting()
	else:
		turn_off("The microphone is not allowed. It can be allowed in the headset's settings.")


## Mute on or off. On, a recording stops at once and what was said is not used.
func set_muted(on: bool) -> void:
	_muted = on
	if on and state in [State.LISTENING, State.RECOGNISING]:
		_drop()
		_say(MUTED_TITLE, "Nothing was used. " + MUTED_HELP, VoiceCard.AMBER)
	_show_state()


func turn_off(why: String) -> void:
	_drop()
	link.close()
	_dialled = false
	_forget_choices()
	card_away()
	state = State.OFF
	_show_state(why)


## The connection to the graph's server went or is another now.
func server_changed() -> void:
	if state in [State.OFF, State.ASKING]:
		return
	# The numbers on offer are this server's.
	if not _choices.is_empty():
		_forget_choices()
		card_away()
	interrupt("The connection to the server was lost.")
	link.close()
	_begin_connecting()


# Encrypted, or to this device. An address that cannot be read is neither.
func _is_private() -> bool:
	var address: Dictionary = ServerTrust.read_address(_scene._vc_conn.ws_base)
	return address.has("base") and (bool(address["secure"]) or bool(address["loopback"]))


# Every way on leads through here, a permission answered after the server changed included.
func _begin_connecting() -> void:
	if not _is_private():
		turn_off("Off: this connection is not encrypted, so others could listen.")
		return
	state = State.CONNECTING
	_retry = RETRY_MIN_SEC
	_dial_in = 0.0
	_dialled = false
	_show_state("Connecting…")


func _dial() -> void:
	_dialled = true
	link.open(_scene._vc_conn.ws_base + SPEECH_PATH, _scene._vc_conn._nostr_secret_hex)


func _connection_lost() -> void:
	link.close()
	_dialled = false
	state = State.CONNECTING
	_dial_in = _retry
	_retry = minf(_retry * 2.0, RETRY_MAX_SEC)
	_show_state("Voice cannot reach the server. Trying again…")


# --- the control ------------------------------------------------------------------

func _physics_process(delta: float) -> void:
	step(delta, _control_held())


func _control_held() -> bool:
	if _hud != null and _hud.has_method("voice_button_held") and _hud.voice_button_held():
		return true
	var c: XRController3D = _scene.right_controller
	if c == null or not c.get_is_active() or not c.is_button_pressed("primary_click"):
		return false
	# A press off centre is meant to move the wearer.
	return _was_held or c.get_vector2("primary").length() < STICK_CENTRE


func step(delta: float, held: bool) -> void:
	# Before the server is heard: an answer must not move a wearer who is reading a case.
	var case_open: bool = _case_open()
	if case_open:
		_make_way()
	elif _case_was:
		_show_state()
	_case_was = case_open
	# The state is brought up to date first, so that a press is judged by what is so now.
	for e: Dictionary in link.poll():
		_on_event(e)
	if state == State.CONNECTING and not _dialled and _scene._vc_conn.is_connected_now():
		_dial_in -= delta
		if _dial_in <= 0.0:
			_dial()
	# A controller that drops out has not been let go by the wearer.
	if state == State.LISTENING and _by_stick and not _scene.right_controller.get_is_active():
		interrupt("The controller was lost.")
	# Only a fresh press starts anything: a control held through a prompt or an
	# interruption must be let go first.
	if held and not _was_held:
		_press()
	elif not held and _was_held and state == State.LISTENING:
		_release()
	_was_held = held
	if state == State.LISTENING:
		_listen(delta)
	elif state == State.RECOGNISING:
		_waited += delta
		if _waited > ANSWER_MAX_SEC:
			link.cancel()
			state = State.READY
			_say("No answer", "The server did not answer in time.", VoiceCard.AMBER)
	if not _choices.is_empty() and not _menu_open():
		_choices.clear()
		card_away()
	if card != null:
		card.step(delta)


# A case on the panel wants the whole of the wearer's attention: nothing is recorded or
# drawn while one is open (the panel has no way to leave one but to decide it).
func _case_open() -> bool:
	return _hud != null and _hud.get("intervention_panel") != null and _hud.intervention_panel.visible


func _make_way() -> void:
	_drop()
	_forget_choices()
	card_away()


func _press() -> void:
	if _case_was:
		if is_on() and _hud.has_method("set_voice_state"):
			_hud.set_voice_state(true, state >= State.READY, "Not while an approval is waiting. Decide it first.")
		return
	if state == State.OFF:
		return  # the wearer has not asked for this control to do anything
	if _muted:
		_say(MUTED_TITLE, MUTED_HELP, VoiceCard.AMBER)
		return
	match state:
		State.ASKING:
			_say("Not yet", "Allow the microphone first, then hold again.", VoiceCard.AMBER)
			return
		State.CONNECTING:
			_say("Not yet", "Voice is still connecting to the server.", VoiceCard.AMBER)
			return
	link.cancel()  # a request still being worked on gives way to this one
	_yield_beat(true)
	if not mic.start():
		mic.stop()
		_yield_beat(false)
		state = State.READY
		_say("No microphone", "The microphone did not start.", VoiceCard.AMBER)
		return
	state = State.LISTENING
	var c: XRController3D = _scene.right_controller
	_by_stick = c != null and c.get_is_active() and c.is_button_pressed("primary_click")
	_held_sec = 0.0
	_utterance = 0
	_say("Wait…", "", VoiceCard.AMBER, 0.0)
	_show_live(true)


func _listen(delta: float) -> void:
	_held_sec += delta
	_take_samples()
	if _utterance == 0:
		if _held_sec > MIC_MAX_SEC:
			_drop()
			_say("No microphone", "The microphone gives no sound.", VoiceCard.AMBER)
	elif _held_sec > HOLD_MAX_SEC:
		_drop()
		_say("Too long", "Nothing was used. Let go, then hold and say one thing.", VoiceCard.AMBER)


func _take_samples() -> void:
	var frames: PackedVector2Array = mic.read()
	if frames.is_empty():
		return
	if _utterance == 0:
		# Only now is anything heard, so only now is the wearer told to speak.
		_utterance = link.start(mic.rate())
		_held_sec = 0.0
		_say("●  Listening", "Speak, then let go. For example: go to …", VoiceCard.RED, 0.0)
		_scene._pulse(_scene.right_controller, 0.3, 0.04)
	link.push(frames)


func _release() -> void:
	_take_samples()
	_stop_mic()
	if _utterance == 0 or _held_sec < HOLD_MIN_SEC:
		link.cancel()
		state = State.READY
		_say("Hold while you speak", "Keep it held until you have finished, then let go.", VoiceCard.AMBER)
		return
	link.finish()
	state = State.RECOGNISING
	_waited = 0.0
	_say("Working it out…", "", VoiceCard.BLUE, 0.0)


## Stop at once and use nothing: attention, headset or connection was lost.
func interrupt(why: String) -> void:
	if state == State.LISTENING or state == State.RECOGNISING:
		_drop()
		_say("Stopped", "%s Nothing was used." % why, VoiceCard.AMBER)


## Hands took over from controllers, or the other way round: that ends every press, but
## not as a release. What is already being recognised was released by the wearer.
func input_changed() -> void:
	if state == State.LISTENING:
		interrupt("Hands and controllers changed over.")


# Ends a press or a recognition without using it.
func _drop() -> void:
	if state == State.LISTENING:
		_stop_mic()
	if state == State.LISTENING or state == State.RECOGNISING:
		link.cancel()
		state = State.READY


func _stop_mic() -> void:
	mic.stop()
	_yield_beat(false)
	_show_live(false)


# The beat's microphone and this one are one device: whichever stops, stops both.
func _yield_beat(on: bool) -> void:
	if _scene._beat != null:
		_scene._beat.yield_mic(on)


# --- what the server says ------------------------------------------------------------

func _on_event(e: Dictionary) -> void:
	match str(e["kind"]):
		"ready":
			if not e["configured"]:
				turn_off("This server has no speech recogniser. Its operator can add one.")
			elif state == State.CONNECTING:
				state = State.READY
				_retry = RETRY_MIN_SEC
				_show_state("Ready. Hold the button, or click and hold the right stick, and speak.")
		"utterance":
			# An answer to a press that was dropped, or came before this one.
			if int(e["id"]) != _utterance:
				return
			if state == State.LISTENING and str(e["state"]) == "failed":
				_drop()
				_say("Not heard", str(e["text"]), VoiceCard.AMBER)
			elif state == State.RECOGNISING and str(e["state"]) == "failed":
				state = State.READY
				_say("Not heard", str(e["text"]), VoiceCard.AMBER)
			elif state == State.RECOGNISING and str(e["state"]) == "heard":
				state = State.READY
				_heard(str(e["text"]))
		"refused":
			turn_off(str(e["text"]))
			_say("Voice is off", str(e["text"]), VoiceCard.AMBER)
		"failed":
			var problem: Variant = JSON.parse_string(str(e["problem"]))
			var status: int = int(problem.get("status", 0)) if problem is Dictionary else 0
			if status == 401 or status == 403:
				turn_off("Your account may not use voice on this server. An administrator can change that.")
			elif status == 404:
				turn_off("This server does not offer voice.")
			else:
				_connection_lost()
		"closed":
			interrupt("The connection to the server was lost.")
			_connection_lost()


# --- what was said ------------------------------------------------------------------

func _heard(text: String) -> void:
	var names := PackedStringArray()
	var vids: Array[StringName] = _visible_volumes()
	for vid: StringName in vids:
		names.append(str(_scene.VOLUME_BINDINGS[vid]["name"]))
	var command: Dictionary = VoiceGrammar.parse(text, names, not _choices.is_empty())
	var said: String = "“%s”" % (text if text.length() <= 80 else text.left(79) + "…")
	var kind: String = str(command.get("kind", ""))
	var does: Array = ["Nothing done: that is not something I know. Say “help” for what is.", false]
	match kind:
		"find":
			does = _find(str(command["name"]))
		"choose":
			does = _choose(int(command["index"]))
		"dismiss":
			_forget_choices()
			does = ["Put away.", true]
		"open_document":
			does = _open_document()
		"clear_selection":
			does = ["Selection cleared." if _scene._sel_node >= 0 else "Nothing was selected.", true]
			_scene.clear_volume_selection()
		"reset_view":
			does = _reset_view(vids)
		"labels":
			does = _labels(bool(command["on"]))
		"next_volume":
			var at: int = vids.find(_scene._focused_volume)
			does = _switch(vids[(at + 1) % vids.size()] if vids.size() > 0 else &"")
		"volume":
			does = _switch(vids[int(command["index"])])
		"help":
			_say("You can say", help_text(), VoiceCard.BLUE, HELP_SEC)
			return
	# Names on offer stay to be read for as long as they are.
	var seconds: float = 0.0 if kind == "find" and not _choices.is_empty() else READ_SEC
	_say(said, does[0], VoiceCard.BLUE if does[1] else VoiceCard.AMBER, seconds)


static func help_text() -> String:
	var lines := PackedStringArray()
	for p: PackedStringArray in VoiceGrammar.phrases():
		lines.append(p[0] if p[1] == "" else "%s:  %s" % [p[0], p[1]])
	return "\n".join(lines)


func _visible_volumes() -> Array[StringName]:
	var out: Array[StringName] = []
	for vid: StringName in _scene.VOLUME_ORDER:
		if _scene.VolumePicker.pickable(_scene._volumes.get(vid, null), _scene._sources.get(vid, null)):
			out.append(vid)
	return out


# The node classes of the VisionClaw volumes on show.
func _searched_classes() -> int:
	var mask: int = 0
	for vid: StringName in _visible_volumes():
		if _scene.VOLUME_BINDINGS[vid]["conn"] == &"visionclaw":
			mask |= int(_scene.VOLUME_BINDINGS[vid]["mask"])
	return mask


# The names are those of the graph this headset was sent, which holds only what its user may
# see. A node kept from them is not known here, and is answered as one that does not exist.
func _find(name_said: String) -> Array:
	_forget_choices()
	var client: RefCounted = _scene._vc_conn.client
	var found: Dictionary = client.find_named(name_said, _searched_classes())
	var ids: PackedInt32Array = found["ids"]
	if ids.is_empty():
		return ["No node of that name in the volumes shown.", false]
	if found["sure"]:
		return _go(ids[0])
	var items: Array = []
	for i: int in ids.size():
		var label: String = str(client.label_of(ids[i]))
		_choices.append({"id": ids[i], "label": label})
		items.append({"label": "%d  %s" % [i + 1, label], "action": "voice_choice:%d" % i})
	if not _open_menu(items):
		_choices.clear()
		return ["Several nodes match. Say more of the name.", false]
	var total: int = int(found["total"])
	var many: String = "%d nodes match" % total if total > 1 else "Did you mean this"
	if total > ids.size():
		many += "; these are the best %d" % ids.size()
	# In full here: the menu's buttons are short.
	var names := PackedStringArray(["%s. Point at one, or hold and say its number:" % many])
	for i: int in _choices.size():
		names.append("%d   %s" % [i + 1, _short(_choices[i]["label"])])
	return ["\n".join(names), true]


func _open_menu(items: Array) -> bool:
	var cam: XRCamera3D = _scene._find_xr_camera()
	if cam == null or _scene._radial == null:
		return false
	var at: Vector3 = cam.global_position - cam.global_transform.basis.z * CHOICE_DISTANCE_M + Vector3.UP * CHOICE_RAISE_M
	_scene._radial_node_id = -1
	_scene._radial_world_pos = at
	_scene._radial.open(items, at)
	_scene._radial.look_at(cam.global_position, Vector3.UP)
	_scene._radial.rotate_object_local(Vector3.UP, PI)
	return true


# Whether the menu on show is still the one with the names on it.
func _menu_open() -> bool:
	var menu: Node3D = _scene._radial
	if menu == null or not menu.visible or _scene._radial_node_id != -1:
		return false
	# Another ring may have been opened over ours, as the one of top labels is.
	var items: Array = menu.get("_items")
	return not items.is_empty() and str(items[0]["action"]).begins_with("voice_choice:")


func _forget_choices() -> void:
	if not _choices.is_empty() and _menu_open():
		_scene._radial.close()
	_choices.clear()


## One of the names was pointed at in the menu.
func choose(index: int) -> void:
	var does: Array = _choose(index)
	_say("Chosen", does[0], VoiceCard.BLUE if does[1] else VoiceCard.AMBER, READ_SEC)


func _choose(index: int) -> Array:
	if index < 0 or index >= _choices.size():
		return ["There is no such number in the list.", false]
	var chosen: Dictionary = _choices[index]
	_forget_choices()
	# The graph may have been sent anew since, with other numbers for its nodes.
	var client: RefCounted = _scene._vc_conn.client
	if str(client.label_of(chosen["id"])) != chosen["label"] or not client.can_find(chosen["id"], _searched_classes()):
		return ["That node is no longer there.", false]
	return _go(chosen["id"])


func _go(id: int) -> Array:
	var vid: StringName = _scene._volume_of_node(id)
	_scene.select_volume_node(vid, &"visionclaw", id)
	var label: String = _short(str(_scene._vc_conn.client.label_of(id)))
	var refused: String = _travel(id)
	if refused != "":
		return ["%s is selected, but you were not moved. %s" % [label, refused], false]
	return ["Going to %s." % label, true]


# "" once the move is under way, else why there is none. The scene's own method does not
# say, so what stops it is asked first and what it began is looked at after.
func _travel(id: int) -> String:
	if _scene._any_grab_id() != -1:
		return "Let go of the node first."
	var dark: bool = _scene._reduced_motion and _scene._portals != null
	if dark and _scene._portals.is_transitioning():
		return "The view is still changing."
	_scene._teleport_to_node(id)
	var moving: bool = _scene._portals.is_transitioning() if dark else _scene._teleport_active
	return "" if moving else "There is no way there from here."


func _reset_view(vids: Array[StringName]) -> Array:
	if vids.is_empty():
		return ["No volume is in view.", false]
	_scene.fit_focused_volume()
	return ["View reset.", true]


func _open_document() -> Array:
	if _scene._sel_node < 0:
		return ["Select a node first, or say “go to” and its name.", false]
	if _scene._sel_conn != &"visionclaw":
		return ["The selected node has no page.", false]
	var label: String = str(_scene._vc_conn.client.label_of(_scene._sel_node))
	_scene._open_node_document(_scene._sel_node)
	# A name with no letters or digits of the page service's kind has no page address.
	if not _hud.document_panel.visible or _hud._doc_title != label:
		return ["There is no page for that node.", false]
	return ["Opening the page of %s." % _short(label), true]


# For now only: the number of labels the wearer set on the Encode page stays stored.
func _labels(on: bool) -> Array:
	_scene.show_labels(on)
	return ["Labels shown." if on else "Labels hidden. Selected and pointed-at nodes keep theirs.", true]


func _switch(vid: StringName) -> Array:
	if vid == &"":
		return ["No volume is in view.", false]
	if _scene._portals != null and _scene._portals.entered_id() != &"":
		return ["Leave this volume's space first.", false]
	if _scene._any_grab_id() != -1:
		return ["Let go of the node first: the volumes cannot change places while you hold it.", false]
	_scene._on_volume_action("volume_focus:%s" % vid)
	_scene._on_volume_action("volume_front:%s" % vid)
	return ["%s is in front." % _scene.VOLUME_BINDINGS[vid]["name"], true]


static func _short(label: String) -> String:
	return label if label.length() <= 60 else label.left(59) + "…"


# --- what the wearer sees -------------------------------------------------------------

func _say(title: String, body: String, colour: Color, seconds: float = READ_SEC) -> void:
	var cam: XRCamera3D = _scene._find_xr_camera()
	if cam == null or _case_open():
		return
	if card == null:
		card = VoiceCard.new()
		cam.add_child(card)
	card.show_text(title, body, colour, seconds)


## Whether the card is in view. The scene counts no approval while it is.
func card_visible() -> bool:
	return card != null and card.visible


func card_away() -> void:
	if card != null:
		card.put_away()


var _line: String = ""


func _show_state(line: String = _line) -> void:
	_line = line
	if _hud != null and _hud.has_method("set_voice_state"):
		var ready_to_hear: bool = state >= State.READY
		var shown: String = "%s. %s" % [MUTED_TITLE, MUTED_HELP] if _muted and ready_to_hear else line
		_hud.set_voice_state(is_on(), ready_to_hear, shown)


func _show_live(live: bool) -> void:
	if _hud != null and _hud.has_method("set_voice_live"):
		_hud.set_voice_live(live)
