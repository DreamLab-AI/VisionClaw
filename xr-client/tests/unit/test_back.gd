extends "res://addons/gut/test.gd"

# Back: undoes the last jump, Enter or Fit view, however it was asked for, and always in the dark.

const BackHistory := preload("res://scripts/back_history.gd")

var _scene: Node3D
var _rig: Node3D


func before_each() -> void:
	_scene = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	add_child(_scene)
	await get_tree().process_frame
	_scene.set_physics_process(false)
	_rig = _scene.get_node("XROrigin3D")


func after_each() -> void:
	_scene.queue_free()
	await get_tree().process_frame


func _settle() -> void:
	for i: int in 200:
		_scene._portals.tick(0.02)


# The rig must not move until the view is dark.
func _back_in_the_dark(want: Transform3D) -> void:
	var before: Transform3D = _rig.transform
	assert_eq(_scene.go_back(), "")
	assert_eq(_rig.transform, before, "not in the light")
	for i: int in 200:
		_scene._portals.tick(0.02)
		if not _rig.transform.is_equal_approx(before):
			assert_gt(_scene._portals.fade_alpha(), 0.95, "moved in the dark only")
			break
	_settle()
	assert_true(_rig.transform.is_equal_approx(want), "back where the wearer stood")


func test_nothing_to_go_back_to_is_said() -> void:
	assert_ne(_scene.go_back(), "")
	assert_true(_scene.hud._back.disabled)


func test_back_undoes_a_move_across_the_floor() -> void:
	var home: Transform3D = _rig.transform
	_scene._travel_to(_rig.global_position + Vector3(2.0, 0.0, 1.0))
	_settle()
	assert_false(_rig.transform.is_equal_approx(home), "precondition")
	assert_false(_scene.hud._back.disabled)
	_back_in_the_dark(home)
	assert_true(_scene.hud._back.disabled, "and there is no more")


func test_back_undoes_fit_view() -> void:
	var turned := Transform3D(Basis(Vector3.UP, 0.7), Vector3(1.0, 0.5, -2.0))
	_scene._arrangement.global_transform = turned
	_scene._manual_transform = true
	_scene._on_hud_control("fit_view")
	assert_false(_scene._manual_transform)
	assert_false(_scene._arrangement.global_transform.is_equal_approx(turned), "precondition")
	assert_eq(_scene.go_back(), "")
	_settle()
	assert_true(_scene._arrangement.global_transform.is_equal_approx(turned))
	assert_true(_scene._manual_transform)


func test_back_leaves_a_box_that_was_entered() -> void:
	var home: Transform3D = _rig.transform
	_scene._portals.offline_check = func(_id: StringName) -> bool: return false  # no server here
	_scene._on_hud_control("volume_enter:ontology")
	_settle()
	assert_eq(_scene._portals.entered_id(), &"ontology", "precondition")
	assert_eq(_scene.go_back(), "")
	_settle()
	assert_eq(_scene._portals.entered_id(), &"")
	assert_true(_rig.transform.is_equal_approx(home))


func test_back_waits_while_the_view_changes() -> void:
	_scene._travel_to(_rig.global_position + Vector3(2.0, 0.0, 0.0))
	assert_string_contains(_scene.go_back(), "Wait")
	assert_eq(_scene._history.size(), 1, "and is still there to undo")
	_settle()


func test_another_server_has_no_way_back() -> void:
	_scene._travel_to(_rig.global_position + Vector3(2.0, 0.0, 0.0))
	_settle()
	_scene._history.clear()
	_scene._sync_back()
	assert_true(_scene.hud._back.disabled)


func test_a_place_inside_a_box_that_was_left_is_no_way_back() -> void:
	var h := BackHistory.new()
	h.push("out", Transform3D.IDENTITY, {}, false, &"")
	h.push("in", Transform3D.IDENTITY, {}, false, &"ontology")
	assert_eq(h.last(&"ontology")["what"], "in")
	assert_eq(h.last(&"")["what"], "out")
	for i: int in 40:
		h.push("x", Transform3D.IDENTITY, {}, false, &"")
	assert_eq(h.size(), BackHistory.MOST)
