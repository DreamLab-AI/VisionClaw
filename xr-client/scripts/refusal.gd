extends RefCounted
## Used via `const Refusal := preload("res://scripts/refusal.gd")`.
##
## What is missing when the server refuses a signed request. 401: it does not know who asks. 403: it
## does, and they may not. The two need different help, and no role helps with the first.

## What a route takes (rbac_gate.rs `required_level`, memory_cloud_handler.rs).
const EDITOR := "Editor"
const ADMIN := "Admin or Owner"


## `role` is the least the route takes; `has_key` whether this headset signs with a key of its own.
static func why(code: int, body: PackedByteArray, has_key: bool, role: String) -> String:
	var said: String = body.get_string_from_utf8()
	if code == 403:
		if said.contains("read_only_demo"):
			return "This server is a public demo, where nothing can be changed (HTTP 403)."
		return "The server knows this headset, but its role is too low (HTTP 403). This takes %s, which the server's owner can give." % role
	if not has_key:
		return "This headset has no key of its own, so the server does not know who asks (HTTP 401). Set XR_NOSTR_SECRET, or VISIONCLAW_DEV_MODE=1 on a dev server."
	if said.contains("system clock"):
		return "The clocks of this headset and the server differ (HTTP 401). Check date and time on both."
	if said.contains("not the one that was signed"):
		return "What the server got is not what this headset signed (HTTP 401). Something on the way changed it."
	return "The server did not accept this headset's signature (HTTP 401). Try again, and check date and time if it goes on."
