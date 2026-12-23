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


static func _load() -> ConfigFile:
	var cfg := ConfigFile.new()
	var _missing := cfg.load(HeadsetConfig.file())
	return cfg


## Tells the native side what was stored. Once, before anything connects.
static func restore() -> void:
	var cfg := _load()
	if not cfg.has_section(SERVERS):
		return
	for authority: String in cfg.get_section_keys(SERVERS):
		var kept: Variant = cfg.get_value(SERVERS, authority)
		if not kept is Dictionary:
			continue
		if (kept as Dictionary).has("fingerprint"):
			ServerTrust.pin(authority, str(kept["fingerprint"]), str(kept.get("certificate", "")))
		elif kept.get("public", false) == true:
			ServerTrust.mark_public(authority)


## Trusts exactly this certificate at `authority`, now and from now on.
static func pin(authority: String, certificate: Dictionary) -> bool:
	var ok: bool = ServerTrust.pin(authority, str(certificate.get("fingerprint", "")), str(certificate.get("pem", "")))
	if ok:
		store(authority)
	return ok


static func forget(authority: String) -> void:
	ServerTrust.forget(authority)
	store(authority)


## Writes what the native side knows of `authority`, if that is news.
static func store(authority: String) -> void:
	var known: Dictionary = ServerTrust.known(authority)
	known.erase("name")
	var cfg := _load()
	var before: Variant = cfg.get_value(SERVERS, authority, {})
	if before is Dictionary and (before as Dictionary).recursive_equal(known, 2):
		return
	cfg.set_value(SERVERS, authority, known if not known.is_empty() else null)
	cfg.save(HeadsetConfig.file())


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


## True for plain ws or http to another machine: what is sent can be read on the way.
static func is_exposed(base: String) -> bool:
	var a: Dictionary = ServerTrust.read_address(base)
	return a.has("base") and not bool(a["secure"]) and not bool(a["loopback"])


## Whether only the wearer can say how to go on.
static func asks_wearer(problem: Dictionary) -> bool:
	return str(problem.get("kind", "")) in ["first_use", "changed", "public_lost"]


## Whether the server answered, and said no.
static func is_refusal(problem: Dictionary) -> bool:
	return int(problem.get("status", 0)) in [401, 403]


# --- servers used lately ---------------------------------------------------------

static func recent() -> Array[Dictionary]:
	var out: Array[Dictionary] = []
	var kept: Variant = _load().get_value(RECENT, "list", [])
	if kept is Array:
		for e: Variant in kept:
			if e is Dictionary and ServerTrust.read_address(str(e.get("ws", ""))).has("base"):
				out.append(e)
	return out


## Puts `server` first, once.
static func add_recent(server: Dictionary) -> void:
	var list: Array = [server]
	for e: Dictionary in recent():
		if str(e["ws"]) != str(server["ws"]) and list.size() < RECENT_MAX:
			list.append(e)
	var cfg := _load()
	if cfg.get_value(RECENT, "list", []) == list:
		return
	cfg.set_value(RECENT, "list", list)
	cfg.save(HeadsetConfig.file())


## Makes `server` the one this headset starts with.
static func save_server(server: Dictionary) -> void:
	var cfg := _load()
	for key: String in ["ws", "http", "codescape"]:
		var name: String = "codescape_ws" if key == "codescape" else "backend_" + key
		var v: String = str(server.get(key, ""))
		cfg.set_value(HeadsetConfig.SECTION, name, v if v != "" else null)
	cfg.save(HeadsetConfig.file())
