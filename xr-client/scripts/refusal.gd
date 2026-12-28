extends RefCounted
## Used via `const Refusal := preload("res://scripts/refusal.gd")`.
##
## What is missing when the server refuses a signed request. 401: it does not know who asks. 403: it
## does, and they may not. The two need different help, and no role helps with the first.

## What a route takes (rbac_gate.rs `required_level`, memory_cloud_handler.rs).
const EDITOR := "Editor"
const ADMIN := "Admin or Owner"

## A headset on its own makes its key on the first start; this is said when it has none.
const NO_KEY := "This headset could not read or make its own key, so it cannot sign in. Check that it has free space, then restart the app."

## Whether this is a headset on its own, which has no development sign-in to fall back on: its
## servers are release builds, which refuse it (ADR-2242). A test sets it.
static var standalone: bool = OS.has_feature("android")

## A key that is there but cannot be read: "" none, "given" XR_NOSTR_SECRET, "kept" the headset's
## own. HeadsetConfig.nostr_secret() says which.
static var key_fault: String = ""
const BAD_KEY_GIVEN := "The key given in XR_NOSTR_SECRET is not valid, so this headset signs nothing. Set it to the whole key, 64 characters of 0 to 9 and a to f, or remove it, then restart the app."
const BAD_KEY_KEPT := "The key this headset keeps is not valid, so it signs nothing. Clear the app's data in the headset's settings to make a new one, then ask the server's owner to let it in."
const NO_KEY_AT_DESK := "This headset has no key of its own, so it signs nothing. Set XR_NOSTR_SECRET and restart it."


## What a wearer without a key is told.
static func key_notice() -> String:
	match key_fault:
		"given":
			return BAD_KEY_GIVEN
		"kept":
			return BAD_KEY_KEPT
	return NO_KEY if standalone else NO_KEY_AT_DESK


## Whether that is said unasked: a developer's desk without a key is no fault.
static func wearer_must_hear() -> bool:
	return standalone or key_fault != ""


## `role` is the least the route takes; `has_key` whether this headset signs with a key of its own.
static func why(code: int, body: PackedByteArray, has_key: bool, role: String) -> String:
	var said: String = body.get_string_from_utf8()
	if code == 403:
		if said.contains("read_only_demo"):
			return "This server is a public demo, where nothing can be changed (HTTP 403)."
		return "The server knows this headset, but its role is too low (HTTP 403). This takes %s, which the server's owner can give." % role
	if not has_key and wearer_must_hear():
		return key_notice() + " (HTTP 401)"
	if not has_key:
		return "This headset has no key of its own, so the server does not know who asks (HTTP 401). Set XR_NOSTR_SECRET, or VISIONCLAW_DEV_MODE=1 on a dev server."
	if said.contains("system clock"):
		return "The clocks of this headset and the server differ (HTTP 401). Check date and time on both."
	if said.contains("not the one that was signed"):
		return "What the server got is not what this headset signed (HTTP 401). Something on the way changed it."
	return "The server did not accept this headset's signature (HTTP 401). Try again, and check date and time if it goes on."
