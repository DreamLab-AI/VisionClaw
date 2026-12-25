extends RefCounted

## Which servers this headset trusts, kept in its settings file, and the servers it used
## lately (ADR-2246). The rule itself is in rust/src/secure.rs, which judges every socket;
## here its pins are stored, and handed to Godot's own HTTP requests so that they are held to
## the same certificate.
##
## `headset.cfg`, section `servers`: `host:port` = {fingerprint, certificate} for a server
## the wearer confirmed, or {public: true} for one that has shown a public certificate.
## Section `recent`: `list` = [{ws, http, codescape}], newest first. No secret is in either.

const HeadsetConfig := preload("res://scripts/headset_config.gd")
const SERVERS := "servers"
const RECENT := "recent"
const RECENT_MAX: int = 4

## Set by `restore` when what was stored could not all be read back, and ever after: a server
## may then seem new that was confirmed before.
static var damaged: bool = false


static func _load() -> ConfigFile:
	var cfg := ConfigFile.new()
	var _missing := cfg.load(HeadsetConfig.file())
	return cfg


# Written beside the file and moved over it, so that an app stopped in mid-write leaves
# the old one whole.
static func _save(cfg: ConfigFile) -> Error:
	var path: String = HeadsetConfig.file()
	var err: Error = cfg.save(path + ".tmp")
	if err != OK:
		return err
	return DirAccess.rename_absolute(path + ".tmp", path)


## Tells the native side what was stored. Once, before anything connects.
static func restore() -> void:
	var path: String = HeadsetConfig.file()
	var cfg := ConfigFile.new()
	var unread: bool = FileAccess.file_exists(path) and cfg.load(path) != OK
	var lost: bool = unread
	if cfg.has_section(SERVERS):
		for authority: String in cfg.get_section_keys(SERVERS):
			var kept: Variant = cfg.get_value(SERVERS, authority)
			if not kept is Dictionary:
				lost = true
			elif (kept as Dictionary).has("fingerprint"):
				if not ServerTrust.pin(authority, str(kept["fingerprint"]), str(kept.get("certificate", ""))):
					lost = true
			elif kept.get("public", false) == true:
				ServerTrust.mark_public(authority)
			else:
				lost = true
	damaged = lost or cfg.get_value("state", "damaged", false) == true
	if not lost:
		return
	push_warning("NetTrust: %s could not all be read; a copy is kept beside it" % path)
	DirAccess.copy_absolute(path, path + ".damaged")
	cfg.set_value("state", "damaged", true)
	_save(cfg)


## Trusts exactly this certificate at `authority`, now and from now on.
static func pin(authority: String, certificate: Dictionary) -> bool:
	var ok: bool = ServerTrust.pin(authority, str(certificate.get("fingerprint", "")), str(certificate.get("pem", "")))
	if ok:
		store(authority)
	return ok


## Writes what the native side knows of `authority`, if that is news.
static func store(authority: String) -> void:
	var known: Dictionary = ServerTrust.known(authority)
	if known.is_empty():
		return
	known.erase("name")
	var cfg := _load()
	var before: Variant = cfg.get_value(SERVERS, authority, {})
	if before is Dictionary and (before as Dictionary).recursive_equal(known, 2):
		return
	cfg.set_value(SERVERS, authority, known)
	_save(cfg)


## What an HTTP request to `base` must be given. A confirmed certificate is the only one it
## then accepts; any other server is verified against the public authorities.
static func tls_options(base: String) -> TLSOptions:
	var known: Dictionary = ServerTrust.known(authority_of(base))
	if not known.has("certificate"):
		return TLSOptions.client()
	var cert := X509Certificate.new()
	if cert.load_from_string(str(known["certificate"])) != OK:
		return TLSOptions.client()
	# The certificate itself is the proof of who this is; it seldom names a home address.
	return TLSOptions.client(cert, str(known["name"]))


static func authority_of(base: String) -> String:
	return str(ServerTrust.read_address(base).get("authority", ""))


## Holds `req` to what is known of `base`. No redirect is followed: one would lead off the
## connection that was judged, to another server or to plain http, with the request's
## signature on it.
static func secure_request(req: HTTPRequest, base: String) -> void:
	req.set_tls_options(tls_options(base))
	req.max_redirects = 0


const EXPOSED := "Not encrypted: others on the network could listen, and somebody who alters the traffic could act as you."


## True for plain ws or http to another machine: what is sent can be read on the way.
static func is_exposed(base: String) -> bool:
	var a: Dictionary = ServerTrust.read_address(base)
	return a.has("base") and not bool(a["secure"]) and not bool(a["loopback"])


## Whether only the wearer can say how to go on.
static func asks_wearer(problem: Dictionary) -> bool:
	return str(problem.get("kind", "")) in ["first_use", "changed", "public_lost"]


## Whether the server answered, and said no, or is too old to be answered: only its owner can mend that.
static func is_refusal(problem: Dictionary) -> bool:
	return int(problem.get("status", 0)) in [401, 403] or refuses_sign_in(problem)


## Whether this headset and the server do not agree on signing in to a room (ADR-2264).
static func refuses_sign_in(problem: Dictionary) -> bool:
	return str(problem.get("kind", "")) in ["old_server", "sign_in_refused"]


# --- servers used lately ---------------------------------------------------------

static func recent() -> Array[Dictionary]:
	var out: Array[Dictionary] = []
	var kept: Variant = _load().get_value(RECENT, "list", [])
	if kept is Array:
		for e: Variant in kept:
			if e is Dictionary and ServerTrust.read_address(str(e.get("ws", ""))).has("base"):
				out.append(e)
	return out


# An address from the environment or an edited file may carry a password or a token. Only
# what could have been typed on the panel is copied anywhere.
static func _without_credentials(server: Dictionary) -> Dictionary:
	var out: Dictionary = server.duplicate()
	for key: String in out:
		if str(out[key]) != "" and not ServerTrust.read_address(str(out[key])).has("base"):
			out[key] = ""
	return out


## Puts `server` first, once.
static func add_recent(server: Dictionary) -> void:
	server = _without_credentials(server)
	if str(server.get("ws", "")) == "":
		return
	var list: Array = [server]
	for e: Dictionary in recent():
		if str(e["ws"]) != str(server["ws"]) and list.size() < RECENT_MAX:
			list.append(e)
	var cfg := _load()
	if cfg.get_value(RECENT, "list", []) == list:
		return
	cfg.set_value(RECENT, "list", list)
	_save(cfg)


## Makes `server` the one this headset starts with.
static func save_server(server: Dictionary) -> void:
	server = _without_credentials(server)
	var cfg := _load()
	for key: String in ["ws", "http", "codescape"]:
		var name: String = "codescape_ws" if key == "codescape" else "backend_" + key
		var v: String = str(server.get(key, ""))
		cfg.set_value(HeadsetConfig.SECTION, name, v if v != "" else null)
	_save(cfg)
