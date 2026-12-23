@tool
extends EditorExportPlugin

## Godot 4.8 exports a generic OpenXR app without the OpenXR Vendors plugin. A Quest also
## wants these, taken from that plugin's Meta export (GodotVR/godot_openxr_vendors,
## meta_export_plugin.cpp): the hand tracking feature, or the system offers controllers
## only; its version; the headsets supported; and Meta's own launch category. The tracking
## rate is left at the default: Meta keeps the high one for fitness and rhythm apps, and it
## turns keyboard tracking off.
## The hand tracking permission is in export_presets.cfg with the other permissions.


func _get_name() -> String:
	return "VisionClawQuest"


func _supports_platform(platform: EditorExportPlatform) -> bool:
	return platform is EditorExportPlatformAndroid


func _get_android_manifest_element_contents(_platform: EditorExportPlatform, _debug: bool) -> String:
	# Not required: controllers do everything hands do.
	return "    <uses-feature android:name=\"oculus.software.handtracking\" android:required=\"false\" />\n"


func _get_android_manifest_application_element_contents(_platform: EditorExportPlatform, _debug: bool) -> String:
	return "        <meta-data android:name=\"com.oculus.supportedDevices\" android:value=\"quest3|quest3s\" />\n" \
			+ "        <meta-data android:name=\"com.oculus.handtracking.version\" android:value=\"V2.0\" />\n"


func _get_android_manifest_activity_element_contents(_platform: EditorExportPlatform, _debug: bool) -> String:
	return "            <intent-filter>\n" \
			+ "                <action android:name=\"android.intent.action.MAIN\" />\n" \
			+ "                <category android:name=\"com.oculus.intent.category.VR\" />\n" \
			+ "            </intent-filter>\n"
