extends Node

## Hold to talk (ADR-2262): hold the control, say one of a few fixed sentences, let go.
##
## The microphone runs only while the control is held, and only once the wearer has turned
## Voice on, which lasts until the app is closed. What was said goes to `/ws/speech` of the
## server the graph comes from; its words come back here and mean something only if
## VoiceGrammar (Rust) knows the sentence. Every command moves the wearer or changes what
## they alone see, but for a task for an agent, which is only proposed (voice_tasks.gd). Nothing
## said or heard is logged or stored.
##
## The control is a click of the right thumbstick or trackpad, or the button on the
## Settings › Voice & beat, which a bare hand holds by pinching. The scene calls `interrupt` when it
## loses the wearer's attention; an interrupted press is dropped, never recognised.
##
## What came of a command is also said aloud, if the server can speak and the wearer has not
## switched that off. The microphone and that voice never run together: a press ends the voice
## before it opens the microphone, and nothing is said during a press.
##
## While the wearer has muted the microphone (Mute, on every page of the panel) no press opens it.

const Refusal := preload("res://scripts/refusal.gd")
const VoiceMic := preload("res://scripts/voice_mic.gd")
const VoiceCard := preload("res://scripts/voice_card.gd")
const VoiceReply := preload("res://scripts/voice_reply.gd")
const VoiceTasks := preload("res://scripts/voice_tasks.gd")
const XrPrefs := preload("res://scripts/xr_prefs.gd")

enum State { OFF, ASKING, CONNECTING, READY, LISTENING, RECOGNISING }

const SPEECH_PATH := "/ws/speech"
const NetTrust := preload("res://scripts/net_trust.gd")
## The longest the control may be held. The server's own limit is a little longer.
const HOLD_MAX_SEC := 10.0
## Let go sooner than this, it was a touch and not a word.
const HOLD_MIN_SEC := 0.3
## The server gives up on its recogniser after ten seconds.
const ANSWER_MAX_SEC := 14.0
## So long it may take to answer that a request is given up, before the connection is.
const CANCEL_MAX_SEC := 5.0
const MicTally := preload("res://scripts/mic_tally.gd")
const LOSING := "The microphone is losing sound."
const LOSING_CABLE := " Check its USB connection."
## A microphone that gives nothing for so long does not work.
const MIC_MAX_SEC := 2.0
const RETRY_MIN_SEC := 2.0
const RETRY_MAX_SEC := 30.0
const STICK_CENTRE := 0.3
const READ_SEC := 6.0
const HELP_SEC := 20.0
const WORKING_TITLE := "Working it out…"
const XRTheme := preload("res://scripts/xr_theme.gd")

## What words may do that came over a connection without encryption, where somebody on the network
## could have changed them: move the wearer, and change what is shown on this headset. Nothing
## belongs here that approves, sets a task, changes the graph or a setting others share, or changes
## the server. A command that is not named is refused there.
const WITHOUT_ENCRYPTION: Array[String] = [
	"find", "choose", "dismiss", "open_document", "clear_selection", "fit_view", "back", "mute",
	"show", "place", "labels", "next_volume", "volume", "help",
]
## Of what "show" can show, what this headset already holds. Memory is fetched when it is shown,
## with a signed request that whoever changed the words could read the answer to, or use again.
## Hiding asks for nothing.
const SHOWN_WITHOUT_ENCRYPTION: Array[String] = ["knowledge", "ontology", "agent"]
## The pages of the panel that ask the server for nothing when they are opened. The list of agents
## does: whether a source of theirs has fallen silent (graph_parity.gd).
const OPENED_WITHOUT_ENCRYPTION: Array[String] = [
	"room", "legend", "boxes", "colours", "memory", "query", "arrange", "forces", "comfort", "server",
]
const NEEDS_ENCRYPTION := "Nothing done: that needs an encrypted connection to the server."
const SENDING_TITLE := XRTheme.MIC_SENDING
const MUTED_TITLE := XRTheme.MIC_MUTED
const MUTED_HELP := "Press Unmute on the panel to be heard."
const EXPOSED := "Not encrypted: others on this network could listen."
const OUTSIDE := "Off: this connection is not encrypted, and the server is not on your local network."
const CHOICE_DISTANCE_M := 1.0
const CHOICE_RAISE_M := 0.1

var state: State = State.OFF
var mic: RefCounted = VoiceMic.new()
var link: RefCounted = null
var card: Node3D = null
var reply: Node = null
var tasks := VoiceTasks.new()

var _scene: Node3D = null
var _hud: Node3D = null
var _was_held: bool = false
var _by_stick: bool = false     # the press that is being listened to
var _held_sec: float = 0.0
var _waited: float = 0.0
var _utterance: int = 0        # 0 until the microphone has given its first samples
var _hearing: bool = false     # the microphone gives sound in this press
var _tally := MicTally.new()   # how much of it, until the card has said what came of the press
# The first moments of a press, not sent yet: a mere touch of the control is not one.
var _early := PackedVector2Array()
var _earlier: int = 0          # what was still being recognised when this press began
var _late: Dictionary = {}     # its answer, come during the press
var _retry: float = RETRY_MIN_SEC
var _dial_in: float = 0.0      # seconds until the next dial, while CONNECTING
var _dialled: bool = false
# The names on offer: [{id, label}], while the menu that shows them is open.
var _choices: Array[Dictionary] = []
var _case_was: bool = false    # an approval case was open at the last step
var _muted: bool = false
var _given_up_for: float = 0.0  # seconds a request that was given up has gone unanswered
var _speaks: bool = false      # this server can speak
var _replies: bool = true      # and the wearer wants to hear it
var _sending: bool = false   # what was said is still going out, as the panel shows it


func setup(scene: Node3D, hud: Node3D) -> void:
	_scene = scene
	_hud = hud
	link = VoiceLink.create()
	mic.answered.connect(_on_permission)
	reply = VoiceReply.new()
	add_child(reply)
	tasks.setup(self, scene, hud)
	_replies = XrPrefs.get_flag(XrPrefs.KEY_SPOKEN_REPLIES, true)
	var xr: XRInterface = XRServer.find_interface("OpenXR")
	if xr != null and xr.has_signal("user_presence_changed"):
		xr.connect("user_presence_changed", _on_presence)
	_show_state("Voice is off.")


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


# --- the spoken reply --------------------------------------------------------------

## The switch on the panel: whether the wearer wants to hear what came of a command.
func set_replies(on: bool) -> void:
	_replies = on
	XrPrefs.set_flag(XrPrefs.KEY_SPOKEN_REPLIES, on)
	if not on:
		_hush()
	_show_state()


func _speak(line: String) -> void:
	_hush()
	if line == "" or not _speaks or not _replies or _muted or state != State.READY or _case_open():
		return
	_yield_beat(true)
	reply.begin()
	link.speak(line)


func _hush() -> void:
	if reply == null or not reply.is_speaking():
		return
	reply.stop()
	link.hush()
	_yield_beat(false)


func _step_reply(delta: float) -> void:
	if not reply.is_speaking():
		return
	reply.step(delta)
	if not reply.is_speaking():
		_yield_beat(false)


# --- on and off ------------------------------------------------------------------

func set_on(on: bool) -> void:
	if on == is_on():
		_show_state()
		return
	if not on:
		turn_off("Voice is off.")
		return
	if not _scene._nostr_secret_present:
		_show_state(Refusal.key_notice() if Refusal.wearer_must_hear() else "This headset has no key of its own, so the server cannot know who speaks.")
	elif not _may_speak():
		_show_state(OUTSIDE)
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
	if on:
		_hush()
		tasks.drop("The microphone is muted. Nothing was sent.")
	if on and state in [State.LISTENING, State.RECOGNISING]:
		_drop()
		_say(MUTED_TITLE, "Nothing was used. " + MUTED_HELP, VoiceCard.AMBER)
	elif card != null and not card.text().begins_with(MUTED_TITLE):
		card.note(MUTED_TITLE, on)
	elif card != null and not on:
		card_away()  # it says how to unmute, which has just been done
	_show_state()


func turn_off(why: String) -> void:
	_hush()
	tasks.drop("Voice is off. Nothing was sent.")
	_drop()
	_tally.reset()
	_speaks = false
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
	_hush()
	_speaks = false
	# The numbers on offer are this server's.
	if not _choices.is_empty():
		_forget_choices()
		card_away()
	card_away()  # it may name a node of the graph that was
	interrupt("The connection to the server was lost.")
	tasks.forget_server()
	link.close()
	_begin_connecting()


# Encrypted, or not to a number outside the local network. Only so that the wearer is told before
# anything is dialled: VoiceLink judges the address it has reached, whatever the name.
func _may_speak() -> bool:
	var address: Dictionary = ServerTrust.read_address(_scene._vc_conn.ws_base)
	return address.has("base") and (bool(address["secure"]) or not bool(address["outside"]))


func _others_could_listen() -> bool:
	return is_on() and _exposed()


func _exposed() -> bool:
	return NetTrust.is_exposed(_scene._vc_conn.ws_base)


# Every way on leads through here, a permission answered after the server changed included.
func _begin_connecting() -> void:
	if not _may_speak():
		turn_off(OUTSIDE)
		return
	state = State.CONNECTING
	_retry = RETRY_MIN_SEC
	_tally.reset()
	_dial_in = 0.0
	_dialled = false
	_show_state("Connecting…")
	if _others_could_listen():
		_say("Voice is on", "", VoiceCard.AMBER)


func _dial() -> void:
	_dialled = true
	link.open(_scene._vc_conn.ws_base + SPEECH_PATH, _scene._vc_conn._nostr_secret_hex)


func _connection_lost() -> void:
	_hush()
	_tally.reset()
	tasks.lost()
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
		_cut_short("The controller was lost.")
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
	_given_up_for = _given_up_for + delta if link.sending() and state < State.LISTENING else 0.0
	if _given_up_for > CANCEL_MAX_SEC:
		# Only without the connection is it certain that nothing goes out any more.
		_given_up_for = 0.0
		_connection_lost()
		_say("No answer", "The server did not answer. Connecting to it again.", VoiceCard.AMBER)
	_show_sending()
	if not _choices.is_empty() and not _menu_open():
		_choices.clear()
		card_away()
	_step_reply(delta)
	tasks.step(delta)
	if card != null:
		card.step(delta)
		_place_card()


# A case on the panel wants the whole of the wearer's attention: nothing is recorded or
# drawn while one is open (the panel has no way to leave one but to decide it).
func _case_open() -> bool:
	return _hud != null and _hud.get("intervention_panel") != null and _hud.intervention_panel.visible


func _make_way() -> void:
	_hush()
	tasks.drop("")
	_drop()
	_tally.reset()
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
	_earlier = _utterance if state == State.RECOGNISING else 0
	_late = {}
	_tally.reset()
	_early.clear()
	_hearing = false
	_hush()  # before the microphone opens, or it would hear the reply
	tasks.pressed()
	_yield_beat(true)
	var works: bool = mic.start()
	state = State.LISTENING
	var c: XRController3D = _scene.right_controller
	_by_stick = c != null and c.get_is_active() and c.is_button_pressed("primary_click")
	_held_sec = 0.0
	_utterance = 0
	if not works:
		_not_a_press("No microphone", "The microphone did not start.")
		return
	_say("Wait…", "", VoiceCard.AMBER, 0.0)
	_show_live(true)


func _listen(delta: float) -> void:
	_held_sec += delta
	_take_samples()
	if not _hearing:
		if _held_sec > MIC_MAX_SEC:
			_not_a_press("No microphone", "The microphone gives no sound.")
	elif _held_sec > HOLD_MAX_SEC:
		_drop()
		_say("Too long", "Nothing was used. Let go, then hold and say one thing.", VoiceCard.AMBER)


func _take_samples() -> void:
	var frames: PackedVector2Array = mic.read()
	_tally.add(frames.size(), mic.now_usec(), mic.rate(), mic.room())
	if not frames.is_empty() and not _hearing:
		# Only now is anything heard, so only now is the wearer told to speak.
		_hearing = true
		_held_sec = 0.0
		_say(XRTheme.MIC_ON, "Speak, then let go. For example: go to …", VoiceCard.RED, 0.0)
		_scene._pulse(_scene.right_controller, 0.3, 0.04)
	if _utterance != 0:
		link.push(frames)
		return
	_early.append_array(frames)
	if _hearing and _held_sec >= HOLD_MIN_SEC:
		_utterance = link.start(mic.rate())  # takes the place of the one before
		link.push(_early)
		_early.clear()
		if _earlier != 0:
			_earlier = 0
			_say(XRTheme.MIC_ON, "The last one was dropped. Speak, then let go.", VoiceCard.RED, 0.0)


func _release() -> void:
	_take_samples()
	if _utterance == 0:
		_not_a_press("Hold while you speak", "Keep it held until you have finished, then let go.")
		return
	_stop_mic()
	link.finish()
	state = State.RECOGNISING
	_waited = 0.0
	_show_sending()
	_say(SENDING_TITLE if _sending else WORKING_TITLE, "", VoiceCard.BLUE, 0.0)


# The press ended before anything of it was sent. What was said before it goes on.
func _not_a_press(title: String, body: String) -> void:
	_stop_mic()
	_early.clear()
	state = State.READY
	if _earlier == 0:
		_say(title, body, VoiceCard.AMBER)
		return
	_utterance = _earlier
	_earlier = 0
	state = State.RECOGNISING
	_waited += _held_sec
	_say(title, "What you said before is still being worked out.", VoiceCard.AMBER)
	if not _late.is_empty():
		_on_event(_late)


func _show_sending() -> void:
	var now: bool = link.sending()
	if now == _sending:
		return
	_sending = now
	if _hud != null and _hud.has_method("set_voice_sending"):
		_hud.set_voice_sending(now)
	if not now and state == State.RECOGNISING:
		_say(WORKING_TITLE, "", VoiceCard.BLUE, 0.0)


## Stop at once and use nothing: attention, headset or connection was lost.
func interrupt(why: String) -> void:
	_hush()
	tasks.drop("%s Nothing was sent." % why)
	if state == State.LISTENING or state == State.RECOGNISING:
		_drop()
		_say("Stopped", "%s Nothing was used." % why, VoiceCard.AMBER)


## Hands took over from controllers, or the other way round: that ends every press, but
## not as a release. What is already being recognised was released by the wearer.
func input_changed() -> void:
	if state == State.LISTENING:
		_cut_short("Hands and controllers changed over.")


func _cut_short(why: String) -> void:
	if _utterance == 0 and _earlier != 0:
		_not_a_press("Stopped", why)
	else:
		interrupt(why)


# Ends a press or a recognition without using it.
func _drop() -> void:
	if state == State.LISTENING:
		_stop_mic()
	if state == State.LISTENING or state == State.RECOGNISING:
		link.cancel()
		state = State.READY
	_early.clear()
	_earlier = 0


func _stop_mic() -> void:
	mic.stop()
	if _tally.is_losing(mic.rate()):
		print("[Voice] the microphone gave %d frames a second of %d" % [_tally.pace(), mic.rate()])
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
			_speaks = bool(e.get("speaks", false))
			if not e["configured"]:
				turn_off("This server has no speech recogniser. Its operator can add one.")
			elif state == State.CONNECTING:
				state = State.READY
				_retry = RETRY_MIN_SEC
				_show_state("Ready. Hold the button, or click and hold the right stick, and speak.")
			if state != State.OFF:
				# Where words may be somebody else's there are no tasks, whatever an older server offers.
				tasks.ready(bool(e.get("tasks", false)) and not _exposed())
		"utterance":
			# An answer to a press that was dropped, or came before this one.
			if int(e["id"]) != _utterance:
				if int(e["id"]) == _earlier and _earlier != 0 and str(e["state"]) in ["heard", "failed"]:
					_late = e
				return
			if state == State.LISTENING and str(e["state"]) == "failed":
				_drop()
				_say("Not heard", str(e["text"]), VoiceCard.AMBER)
			elif state == State.RECOGNISING and str(e["state"]) == "failed":
				state = State.READY
				_say("Not heard", str(e["text"]), VoiceCard.AMBER)
				_speak(str(e["text"]))
			elif state == State.RECOGNISING and str(e["state"]) == "heard":
				state = State.READY
				_heard(str(e["text"]))
		"task":
			tasks.on_answer(e)
		"spoken":
			var frames: PackedVector2Array = e["frames"]
			if frames.is_empty():
				reply.finish()
			else:
				reply.add(frames)
		"refused":
			turn_off(str(e["text"]))
			_say("Voice is off", str(e["text"]), VoiceCard.AMBER)
		"failed":
			var problem: Variant = JSON.parse_string(str(e["problem"]))
			var status: int = int(problem.get("status", 0)) if problem is Dictionary else 0
			if problem is Dictionary and str(problem.get("kind", "")) == "exposed":
				turn_off(OUTSIDE)
				_say("Voice is off", OUTSIDE.replace("Off: t", "T"), VoiceCard.AMBER)
			elif problem is Dictionary and str(problem.get("kind", "")) == "old_server":
				turn_off("Off: this connection is not encrypted, and the server is too old to use voice on it safely. Update the server.")
			elif status == 401 or status == 403:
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
	_carry_out(VoiceGrammar.parse(text, names, not _choices.is_empty() or tasks.is_open()), text, vids)


func _carry_out(command: Dictionary, text: String, vids: Array[StringName]) -> void:
	var said: String = "“%s”" % (text if text.length() <= 80 else text.left(79) + "…")
	var kind: String = str(command.get("kind", ""))
	var does: Array = ["Nothing done: that is not something I know. Say “help” for what is.", false]
	if kind != "" and _exposed() and not _may_do_exposed(command):
		_say(said, NEEDS_ENCRYPTION, VoiceCard.AMBER, READ_SEC)
		_speak(NEEDS_ENCRYPTION)
		return
	if tasks.is_open() and kind not in ["task", "send_it", "dismiss", "mute"]:
		# The recogniser may have missed a word: the card stays.
		_say(said, "Say “send it”, or “cancel”. The task is still on the panel.", VoiceCard.AMBER)
		return
	match kind:
		"task":
			does = tasks.ask(str(command["agent"]), str(command["text"]))
			if does[1] and tasks.at == VoiceTasks.Step.ASKED:
				_say(said, does[0], VoiceCard.BLUE, 0.0)
				return
		"send_it":
			does = tasks.send_by_voice()
			if does[1]:
				card_away()
				return
		"find":
			does = _find(str(command["name"]))
		"choose":
			does = _choose(int(command["index"]))
		"dismiss":
			_forget_choices()
			if tasks.is_open():
				tasks.cancel()
				return
			does = ["Put away.", true]
		"open_document":
			does = _open_document()
		"clear_selection":
			does = ["Selection cleared." if _scene._sel_node >= 0 else "Nothing was selected.", true]
			_scene.clear_volume_selection()
		"fit_view":
			does = _fit_view(vids)
		"back":
			var why: String = _scene.go_back()
			does = ["Going back.", true] if why == "" else [why, false]
		"mute":
			_hud.mute_toggled.emit(true)
			does = ["%s. %s" % [MUTED_TITLE, MUTED_HELP], true]
		"show":
			does = _show(str(command["what"]), bool(command["on"]))
		"place":
			_hud.show_page(str(command["page"]))
			_scene.summon_hud()
			does = ["It is on the panel.", true]
		"labels":
			does = _labels(bool(command["on"]))
		"next_volume":
			var at: int = vids.find(_scene._focused_volume)
			does = _switch(vids[(at + 1) % vids.size()] if vids.size() > 0 else &"")
		"volume":
			does = _switch(vids[int(command["index"])])
		"help":
			if _scene._hud_in_view():
				_hud.show_page("help")
				_say("You can say", "The list is on the panel, under Help.", VoiceCard.BLUE)
				_speak("The list is on the panel, under Help.")
			else:
				_say("You can say", help_text(), VoiceCard.BLUE, HELP_SEC)
			return
	# Names on offer stay to be read for as long as they are.
	var seconds: float = 0.0 if not _choices.is_empty() else READ_SEC
	_say(said, does[0], VoiceCard.BLUE if does[1] else VoiceCard.AMBER, seconds)
	_speak(does[0])


static func _may_do_exposed(command: Dictionary) -> bool:
	if command["kind"] == "show" and command["on"]:
		return command["what"] in SHOWN_WITHOUT_ENCRYPTION
	if command["kind"] == "place":
		return command["page"] in OPENED_WITHOUT_ENCRYPTION
	return command["kind"] in WITHOUT_ENCRYPTION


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
func searched_classes() -> int:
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
	var found: Dictionary = client.find_named(name_said, searched_classes())
	var ids: PackedInt32Array = found["ids"]
	if ids.is_empty():
		return ["No node of that name in the volumes shown.", false]
	if found["sure"]:
		return go(ids[0])
	var rows: Array[Dictionary] = []
	for id: int in ids:
		rows.append({"id": id, "label": str(client.label_of(id))})
	return offer(rows, int(found["total"]), "nodes")


## Put names up to choose from: `rows` are {id, label}, and {task} if they are agents that a task
## is for.
func offer(rows: Array[Dictionary], total: int, what: String) -> Array:
	_forget_choices()
	var items: Array = []
	for row: Dictionary in rows:
		_choices.append(row)
		items.append({"label": "%d   %s" % [items.size() + 1, row["label"]], "action": "voice_choice:%d" % items.size()})
	var many: String = "%d %s match" % [total, what] if total > 1 else "Did you mean this?"
	if total > rows.size():
		many += "; these are the best %d" % rows.size()
	if not _open_menu(items, many):
		_choices.clear()
		return ["Several %s match. Say more of the name." % what, false]
	return ["%s. Point at one, or hold and say its number." % many.trim_suffix("?"), true]


func _open_menu(items: Array, title: String) -> bool:
	var cam: XRCamera3D = _scene._find_xr_camera()
	if cam == null or _scene._radial == null:
		return false
	var at: Vector3 = cam.global_position - cam.global_transform.basis.z * CHOICE_DISTANCE_M + Vector3.UP * CHOICE_RAISE_M
	_scene._radial_node_id = -1
	_scene.open_menu(items, at, title)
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
	_speak(does[0])


func _choose(index: int) -> Array:
	if index < 0 or index >= _choices.size():
		return ["There is no such number in the list.", false]
	var chosen: Dictionary = _choices[index]
	_forget_choices()
	if chosen.has("task"):
		return tasks.propose(chosen["id"], chosen["label"], chosen["task"])
	# The graph may have been sent anew since, with other numbers for its nodes.
	var client: RefCounted = _scene._vc_conn.client
	if str(client.label_of(chosen["id"])) != chosen["label"] or not client.can_find(chosen["id"], searched_classes()):
		return ["That node is no longer there.", false]
	return go(chosen["id"])


func go(id: int) -> Array:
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


func _fit_view(vids: Array[StringName]) -> Array:
	if vids.is_empty():
		return ["No volume is in view.", false]
	var why: String = _scene.fit_focused_volume()
	if why != "":
		return [why, false]
	return ["The view is fitted. Say “go back” to undo it.", true]


# As the buttons of Show › In view.
func _show(what: String, on: bool) -> Array:
	var called: String = {"agent": "Agents", "memory": "Memory"}.get(what, what.capitalize())
	if what == "memory":
		if _scene._memory_cloud == null:
			return ["There is no memory to show.", false]
		if _scene._memory_cloud.is_enabled() != on:
			_scene._on_hud_control("memory_cloud_toggle")
			if _scene._memory_cloud.is_enabled() != on:
				return ["Memory is not to be had from this server.", false]
	else:
		_scene._on_hud_control("type_toggle:%s:%d" % [what, 1 if on else 0])
		_hud.set_type_visible(what, on)
	return ["%s shown." % called if on else "%s hidden." % called, true]


func _open_document() -> Array:
	if _scene._sel_node < 0:
		return ["Select a node first, or say “go to” and its name.", false]
	if _scene._sel_conn != &"visionclaw":
		return ["The selected node has no page.", false]
	var label: String = str(_scene._vc_conn.client.label_of(_scene._sel_node))
	_scene._open_node_document(_scene._sel_node)
	# A name with no letters or digits of the page service's kind has no page address.
	if not _hud.document_panel.visible or _hud.document.title != label:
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
	var losing: bool = state != State.LISTENING and _tally.is_losing(mic.rate())
	if state != State.LISTENING and state != State.RECOGNISING:
		_tally.reset()  # this card ends the press; a later one is about something else
	var cam: XRCamera3D = _scene._find_xr_camera()
	if cam == null or _case_open():
		return
	if card == null:
		card = VoiceCard.new()
		cam.add_child(card)
	if _others_could_listen():
		body += ("\n" if body != "" else "") + EXPOSED
	# Muted, every card says so: the panel, which shows it on each page, may be out of sight.
	if _muted and not (title + body).contains(MUTED_TITLE):
		body += ("\n" if body != "" else "") + MUTED_TITLE
	# Also when words came back: they are what was left of what was said.
	if losing:
		body += ("\n" if body != "" else "") + LOSING + (LOSING_CABLE if mic.on_a_cable() else "")
	card.show_text(title, body, colour, seconds)
	_place_card()


# Never over the panel or what is pointed at: above the panel's edge while that is in view, else
# low in the view, and up out of the way of a ray that passes through it there.
func _place_card() -> void:
	if not card.visible:
		return
	if _scene._hud_in_view():
		card.stand_on(_hud.get_node("HudPanel"), _scene.HUD_QUAD_H)
		return
	var rays: Array[Transform3D] = []
	for c: XRController3D in [_scene.left_controller, _scene.right_controller]:
		if _scene._hand_tracked(c):
			rays.append(c.global_transform)
	card.stand_low(rays)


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
		if _others_could_listen():
			shown = EXPOSED + "\n" + shown
		_hud.set_voice_state(is_on(), ready_to_hear, shown)
	if _hud != null and _hud.has_method("set_spoken_replies"):
		_hud.set_spoken_replies(_replies, "this server is silent" if state >= State.READY and not _speaks else "")


func _show_live(live: bool) -> void:
	if _hud != null and _hud.has_method("set_voice_live"):
		_hud.set_voice_live(live)
