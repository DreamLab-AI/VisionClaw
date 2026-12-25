extends RefCounted

## Tasks for agents by voice (ADR-2262, decision 11). "Ask Mira to …" makes a proposal on the
## server, which starts nothing. The card on the panel shows it as the server holds it, and only
## Send, or holding to talk again and saying "send it", confirms it: this headset signs what the
## card shows, and the server sends its task only if that is the same. Without encryption the
## words could be somebody else's, so there only the press counts. Whatever takes the wearer's
## attention before that drops it.
##
## A confirmed task is another matter: it waits for the wearer's own signer, often a phone, so the
## headset may well be off by then. Only Cancel stops it.

const TaskCard := preload("res://scripts/hud_task.gd")

enum Step { NONE, ASKED, SHOWN, SIGNING, KEPT, DROPPING }

## The server looks at the forum's board before it answers.
const ANSWER_MAX_SEC := 25.0
## The server keeps a proposal for 60 s. The card goes a little before that.
const LIFE_SEC := 57.0
const POLL_SEC := 5.0
## A confirmation that the server has said nothing of for so long may have gone astray.
const UNHEARD_SEC := 15.0

const SEND := ["send", "Send", "Sends this to the agent, signed by you"]
const CANCEL := ["cancel", "Cancel", "Sends nothing"]
const AGAIN := ["send", "Try again", "Shows the task once more, to be sent as you have signed it"]
const DROP := ["cancel", "Drop it", "Sends nothing more of it"]
const ASIDE := ["aside", "Put aside", "Closes the card. The task stays as it is"]

var at: Step = Step.NONE
var card: TaskCard = null

var _voice: Node = null
var _scene: Node3D = null
var _hud: Node3D = null
var _offered: bool = false     # this server takes tasks
var _number: int = 0
var _proposal: String = ""
var _agent: String = ""
var _text: String = ""
var _board: String = ""
var _column: String = ""
var _node: int = 0             # the agent as this wearer chose it, 0 for a kept task
var _key: String = ""
var _kept: String = ""         # the kept task that the card on show is to send again
var _resending: bool = false   # from Try again until Send
var _heard: bool = false       # the server has answered the confirmation
var _unheard: float = 0.0
var _warning: String = ""      # the name of the agent could be taken for another
var _unknown: String = ""      # what the task names and this wearer's graph does not have
var _why: String = ""          # it was not accepted
var _left: float = 0.0
var _poll_in: float = 0.0
var _aside: bool = false
# The proposal that was on the card when the control was pressed: "send it" means that one.
var _pressed_for: String = ""


func setup(voice: Node, scene: Node3D, hud: Node3D) -> void:
	_voice = voice
	_scene = scene
	_hud = hud
	if hud != null and "task" in hud:
		card = hud.task
		card.chosen.connect(_on_chosen)


## Whether the next words are about a task on the card.
func is_open() -> bool:
	return at == Step.SHOWN or at == Step.KEPT and not _aside


func pressed() -> void:
	_pressed_for = _proposal if is_open() else ""


## The connection is up. `offered`: this server knows of tasks.
func ready(offered: bool) -> void:
	_offered = offered
	if offered:
		_voice.link.last_task()  # one confirmed before the connection was lost


# --- asking ---------------------------------------------------------------------------

## What to say of it: [line, whether it went well]. An empty name is the selected agent.
func ask(name_said: String, text: String) -> Array:
	if not _offered or card == null:
		return ["Tasks for agents are not set up on this server.", false]
	match at:
		Step.SIGNING, Step.DROPPING:
			return ["Your last task still waits for your signer.", false]
		Step.KEPT:
			_aside = false
			_show()
			return ["Your last task is not sent yet. Send it again or drop it first.", false]
	drop("")
	if name_said == "":
		var selected: int = _scene.selected_work_agent()
		if selected == -1:
			return ["Select an agent first, or say its name.", false]
		return propose(selected, _scene._work_agent_name(selected), text)
	var agents: Array[Dictionary] = _scene.work_agents()
	var labels := PackedStringArray(agents.map(func(a: Dictionary) -> String: return a["label"]))
	var found: Dictionary = VoiceGrammar.find_in(name_said, labels)
	var places: PackedInt32Array = found["at"]
	if places.is_empty():
		return ["No agent of that name is here.", false]
	if found["sure"]:
		var one: Dictionary = agents[places[0]]
		return propose(one["id"], one["label"], text)
	var rows: Array[Dictionary] = []
	for i: int in places:
		rows.append({"id": agents[i]["id"], "label": agents[i]["label"], "task": text})
	return _voice.offer(rows, int(found["total"]), "agents")


## Ask the server for a proposal. Nothing starts by it.
func propose(id: int, label: String, text: String) -> Array:
	drop("")
	if _scene._work_agent_name(id) != label or not _scene.work_agents().any(func(a: Dictionary) -> bool: return a["id"] == id):
		return ["That agent is no longer here.", false]
	_agent = label
	_text = text
	_node = id
	_number = _voice.link.propose(id, text)
	at = Step.ASKED
	_left = ANSWER_MAX_SEC
	return ["Looking up where %s takes tasks…" % _voice._short(label), true]


# --- confirming -----------------------------------------------------------------------

func _on_chosen(what: String) -> void:
	match what:
		"send":
			_send()
		"cancel":
			cancel()
		"aside":
			_aside = true
			card.put_away()


## "Send it" was said.
func send_by_voice() -> Array:
	if not is_open():
		return ["There is no task to send.", false]
	if _pressed_for != _proposal or not card.visible or not _scene._hud_in_view():
		_scene.summon_hud()
		return ["Read the task on the panel first, then say it again.", false]
	if not _encrypted():
		return ["This connection is not encrypted, so only a press on the button counts.", false]
	_send()
	return ["", true]


func _send() -> void:
	if at == Step.KEPT:
		# It stands on a new card before it goes.
		_number = _voice.link.propose_again(_proposal)
		_resending = true
		at = Step.ASKED
		_left = ANSWER_MAX_SEC
		return
	if at != Step.SHOWN:
		return
	var shown: Dictionary = card.shown()
	if shown.is_empty():
		return
	at = Step.SIGNING  # at once, so that a second press finds nothing to send
	_voice.link.confirm(_proposal, _node, shown["key"], shown)
	if _kept != "":
		_proposal = _kept
	_kept = ""
	_resending = false
	_heard = false
	_unheard = 0.0
	_poll_in = POLL_SEC
	_show()


func _encrypted() -> bool:
	return str(_scene._vc_conn.ws_base).to_lower().begins_with("wss://")


## Cancel, pressed or said.
func cancel() -> void:
	if at == Step.SHOWN:
		drop("Nothing was sent.")
	elif at == Step.SIGNING:
		_voice.link.withdraw(_proposal)  # its answer says whether it was in time
	elif at == Step.KEPT:
		_voice.link.withdraw(_proposal)
		at = Step.DROPPING
		_poll_in = POLL_SEC
		_show()


## The wearer's attention went elsewhere before they confirmed: nothing is sent. `why` is told,
## unless it is empty.
func drop(why: String) -> void:
	_pressed_for = ""
	if at != Step.ASKED and at != Step.SHOWN:
		return
	if at == Step.SHOWN:
		_voice.link.withdraw(_proposal)
	_forget()
	if why != "":
		_voice._say("Task dropped", why, _voice.VoiceCard.AMBER)


## The connection went. What was confirmed is asked about once there is another.
func lost() -> void:
	drop("The connection to the server was lost. Nothing was sent.")
	_offered = false
	if at == Step.SIGNING:
		_heard = false
		_unheard = UNHEARD_SEC
		_show()


## Another server: the last one's tasks are not to be told here.
func forget_server() -> void:
	_resending = false
	drop("")
	_forget()
	_offered = false


func _forget() -> void:
	if _resending and _offered:
		_voice.link.last_task()  # the kept one is still there
	_resending = false
	_kept = ""
	at = Step.NONE
	_number = 0
	_proposal = ""
	_aside = false
	if card != null:
		card.put_away()


# --- what the server says ---------------------------------------------------------------

func on_answer(e: Dictionary) -> void:
	var state: String = str(e["state"])
	if int(e["id"]) != 0:
		if at != Step.ASKED or int(e["id"]) != _number:
			if state == "proposed":
				_voice.link.withdraw(str(e["proposal"]))  # nobody waits for it any more
		elif state == "proposed":
			_proposed(e)
		else:
			_over("Not sent", str(e["message"]), false)
			_help_with(str(e["code"]))
		return
	var known: bool = _proposal != "" and str(e["proposal"]) == _proposal
	if not known:
		# One that was confirmed before this connection.
		if at == Step.SIGNING and not _heard:
			# The server does not have it, or not yet: its confirmation may still be under way.
			# Given up, it is not sent any more, and the answer says what came of it.
			_voice.link.withdraw(_proposal)
			return
		if at != Step.NONE or not state in ["awaiting_signer", "kept", "taking_back"]:
			if state == "none" and at in [Step.SIGNING, Step.KEPT, Step.DROPPING]:
				_over("Not known", "The server no longer knows of your task. Look at the forum's board.", false)
			return
		_proposal = str(e["proposal"])
		_agent = str(e["agent"])
		_key = ""
		_warning = ""
		_unknown = ""
		_text = ""
		_board = ""
		_column = ""
	match state:
		"awaiting_signer":
			if at != Step.SIGNING or not _heard:
				var doubted: bool = at == Step.SIGNING and _unheard >= UNHEARD_SEC
				at = Step.SIGNING
				_heard = true
				_show()
				if doubted:
					_voice._speak("Your task has reached the server. It waits for your signer.")
		"taking_back":
			if at != Step.DROPPING:
				at = Step.DROPPING
				_show()
		"sent":
			# Nobody is said to work on it: only an event of the agent's own could show that.
			_over("Sent", "Sent. No agent has picked it up yet. The forum shows it when %s does." % _voice._short(_agent), true)
		"kept":
			_why = str(e["message"])
			if at != Step.KEPT:
				at = Step.KEPT
				_aside = false
				_show()
				_voice._speak(_why)
		"not_sent":
			if str(e["code"]) == "too_late":
				_voice._say("Too late", str(e["message"]), _voice.VoiceCard.AMBER)
				_voice.link.last_task()
			elif str(e["code"]) == "task_not_known":
				_over("Not known", str(e["message"]), false)
			else:
				_over("Not sent", str(e["message"]), false)


func _proposed(e: Dictionary) -> void:
	var other: bool = str(e["agent"]) != _agent or str(e["again"]) != (_proposal if _resending else "")
	if _resending:
		_kept = _proposal
		_node = 0
		if _text == "":  # confirmed before this connection, so not known here
			_text = str(e["text"])
	_proposal = str(e["proposal"])
	at = Step.SHOWN
	# The server compares it again with what is signed here.
	if other or str(e["text"]) != _text:
		drop("The server understood another task. Nothing was sent.")
		return
	_key = str(e["key"])
	_board = str(e["board"])
	_column = str(e["column"])
	_warning = str(e["warning"])
	_unknown = _unknown_names()
	_left = LIFE_SEC
	_voice.card_away()
	if not _scene._hud_in_view():
		_scene.summon_hud()
	_show()
	_voice._speak(" ".join(["Ask %s to %s." % [_voice._short(_agent), _text.rstrip(".!? ")], _warning, _unknown, "Send it?"].filter(func(s: String) -> bool: return s != "")))


# A recogniser often gets a name wrong. The task goes as it was said or not at all, so the card
# only says which names are strange here, and nothing of why.
func _unknown_names() -> String:
	var out := PackedStringArray()
	for n: Dictionary in VoiceGrammar.named_in(_text):
		var found: Dictionary
		if n["agent"]:
			var labels := PackedStringArray(_scene.work_agents().map(func(a: Dictionary) -> String: return a["label"]))
			found = VoiceGrammar.find_in(n["name"], labels)
		else:
			found = _scene._vc_conn.client.find_named(n["name"], -1)
		if not found["sure"]:
			out.append("“%s” is not %s." % [n["name"], "an agent here" if n["agent"] else "in your graph"])
	return " ".join(out)


func _over(title: String, line: String, well: bool) -> void:
	_forget()
	_voice._say(title, line, _voice.VoiceCard.BLUE if well else _voice.VoiceCard.AMBER)
	_voice._speak(line)


func _help_with(code: String) -> void:
	if code == "device_not_paired":
		_hud.decisions.request_pairing_code()
	elif code == "task_waiting" or code == "task_under_way":
		_voice.link.last_task()


func _show() -> void:
	if card == null or _aside or _voice._case_open():
		return
	var task: Dictionary = {"agent": _agent, "key": _key, "text": _text, "board": _board, "column": _column}
	match at:
		Step.SHOWN:
			var notice: String = "\n".join([_warning, _unknown, _how_to_send()].filter(func(s: String) -> bool: return s != ""))
			if card.can_be_seen(task, notice):
				card.show_task(task, notice, [SEND, CANCEL])
			else:
				card.show_task(task, "Not all of this can be shown here, so it cannot be sent. Say it in other words.", [CANCEL])
		Step.SIGNING:
			var line: String = "Your confirmation is on its way to the server."
			if _heard:
				line = "Waiting for your signer. It asks twice: for the card on the board, and for the task."
			elif _unheard >= UNHEARD_SEC:
				line = "It is not known whether this was sent: the server has not answered. It is asked again, and the forum's board shows it."
			card.show_task(task, line, [CANCEL, ASIDE])
		Step.KEPT:
			card.show_task(task, _why, [AGAIN, DROP, ASIDE])
		Step.DROPPING:
			card.show_task(task, "Dropping it. If its card is on the board, your signer is asked once more, to take it off.", [ASIDE])


func _how_to_send() -> String:
	if _encrypted():
		return "Nothing is sent until you press Send, or hold to talk and say “send it”."
	return "Nothing is sent until you press Send. This connection is not encrypted: others on the network may read this task and what becomes of it, so saying “send it” does not count."


func step(delta: float) -> void:
	match at:
		Step.ASKED:
			_left -= delta
			if _left <= 0.0:
				_over("No answer", "The server did not answer in time. Nothing was sent.", false)
		Step.SHOWN:
			_left -= delta
			if _left <= 0.0:
				drop("You did not answer in time. Nothing was sent.")
		Step.SIGNING, Step.DROPPING:
			var waited: float = _unheard
			_unheard += delta
			if not _heard and waited < UNHEARD_SEC and _unheard >= UNHEARD_SEC:
				_show()
			_poll_in -= delta
			if _poll_in <= 0.0 and _offered:
				_poll_in = POLL_SEC
				_voice.link.last_task()
	if _voice._case_open():
		if card != null:
			card.put_away()
	elif card != null and not card.visible:
		_show()
