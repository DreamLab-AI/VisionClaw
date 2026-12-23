@tool
extends EditorPlugin

const QuestExport := preload("res://addons/visionclaw_quest/quest_export.gd")

var _export: EditorExportPlugin = null


func _enter_tree() -> void:
	_export = QuestExport.new()
	add_export_plugin(_export)


func _exit_tree() -> void:
	remove_export_plugin(_export)
	_export = null
