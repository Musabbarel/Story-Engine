//! Error catalog and the fixed error format.
//! The labels `ölçülen`, `sınır`, `düzelt`, `bilgi` are part of the fixed format.

use std::fmt;

pub struct ErrorInfo {
    pub code: &'static str,
    pub name: &'static str,
    pub cause: &'static str,
    pub fix: &'static str,
}

macro_rules! catalog {
    ($($id:ident = $code:literal, $name:literal, $cause:literal, $fix:literal;)*) => {
        $(pub const $id: &ErrorInfo = &ErrorInfo { code: $code, name: $name, cause: $cause, fix: $fix };)*
        pub const CATALOG: &[&ErrorInfo] = &[$($id),*];
    };
}

catalog! {
    UNKNOWN_COMMAND = "E0001", "unknown_command",
        "The first argument is not an story-engine command.",
        "Run `story-engine help` and use one of the listed commands.";
    UNKNOWN_ARGUMENT = "E0002", "unknown_argument",
        "The command received a flag or positional argument it does not accept.",
        "Remove it, or check the accepted flags with `story-engine help`.";
    MISSING_VALUE = "E0003", "missing_value",
        "A flag that needs a value was last on the line, or a required argument is absent.",
        "Pass the value, for example `--frames 600`, or `story-engine explain E0001`.";
    BAD_VALUE = "E0004", "bad_value",
        "A flag value could not be parsed or is out of range.",
        "Use a whole number inside the range shown in sınır.";
    UNKNOWN_ERROR_CODE = "E0005", "unknown_error_code",
        "`story-engine explain` was given a code that is not in the catalog.",
        "Use a code printed in an error message, for example E0001. The error shows all valid codes.";
    NEW_NAME_INVALID = "E0006", "new_name_invalid",
        "`story-engine new` was given a name that cannot be used for a Rust module and type.",
        "Use snake_case such as door_timer.";
    NEW_FILE_FAILED = "E0007", "new_file_failed",
        "`story-engine new` could not create the file: it already exists or the folder is not writable.",
        "Choose another name or folder. Existing files are never overwritten.";
    BASELINE_FILE = "E0008", "baseline_file",
        "The bench baseline file cannot be read or written, or is not a baseline of this version.",
        "Check the path, or make it again with `story-engine bench ... --save-baseline FILE`.";
    BASELINE_MISMATCH = "E0009", "baseline_mismatch",
        "The baseline was made on another device or with another resolution, scene, build type or frame count.",
        "Run with the settings shown in sınır, or save a new baseline on this machine.";
    BENCH_REGRESSION = "E0010", "bench_regression",
        "Values of this bench run are worse than the baseline by more than allowed.",
        "Find the change that did it. If it is intended, save a new baseline.";
    PREVIEW_NAME = "E0011", "preview_name",
        "`story-engine preview` was given a node or clip that the file does not have, or that has nothing to show.",
        "Use a name shown in sınır. `story-engine preview` without --node and --clip lists all names.";
    VULKAN_LOADER_MISSING = "E0100", "vulkan_loader_missing",
        "The Vulkan loader library (libvulkan.so.1) could not be loaded.",
        "Install the Vulkan loader and a GPU driver (Linux: vulkan-icd-loader plus vulkan-intel, vulkan-radeon or nvidia-utils).";
    NO_SUITABLE_GPU = "E0101", "no_suitable_gpu",
        "No GPU offers Vulkan 1.3, dynamic rendering, synchronization2 and a graphics queue that can present.",
        "Update the GPU driver. Run `vulkaninfo --summary` to see what the driver reports.";
    WINDOW_FAILED = "E0102", "window_failed",
        "The window system refused to create an event loop or a window.",
        "Run from a graphical session. Check WAYLAND_DISPLAY or DISPLAY is set and reachable from this shell.";
    VULKAN_CALL_FAILED = "E0103", "vulkan_call_failed",
        "A Vulkan call returned an error result.",
        "Look up the VkResult named in the message. With validation layers installed, rerun a dev build for details.";
    BENCH_INCOMPLETE = "E0104", "bench_incomplete",
        "The window was closed before all requested frames were rendered.",
        "Keep the window open until the bench prints its report, and do not minimize it.";
    ARENA_EXHAUSTED = "E0200", "arena_exhausted",
        "An arena allocation did not fit in its fixed capacity. Arenas never grow.",
        "Raise the arena capacity at construction, or allocate less per frame. `high_water()` shows the real peak.";
    INPUT_FILE_UNREADABLE = "E0201", "input_file_unreadable",
        "The input bindings file could not be opened or read.",
        "Check the path and permissions of the .ron file.";
    INPUT_FILE_INVALID = "E0202", "input_file_invalid",
        "The input bindings file is not valid RON for the expected schema (unknown field, wrong variant, syntax).",
        "Fix the line and column shown. Valid names: see docs/ai/input.md. Example: actions: { \"jump\": [Key(Space)] }.";
    INPUT_BINDING_EMPTY = "E0203", "input_binding_empty",
        "An action or axis has an empty binding list, or an empty name.",
        "Give it at least one binding, or delete it from the file.";
    INPUT_BINDING_DUPLICATE = "E0204", "input_binding_duplicate",
        "The same binding is listed twice for one action or axis.",
        "Remove the duplicate entry.";
    INPUT_BINDING_CONFLICT = "E0205", "input_binding_conflict",
        "One key, mouse button or pad button is bound to two different actions.",
        "Keep the binding on one action only, or choose another key for one of them.";
    INPUT_TOO_MANY = "E0206", "input_too_many",
        "More than 64 actions or more than 8 axes are defined.",
        "Merge or remove actions or axes. The limits keep per-step input a small fixed-size record.";
    INPUT_VALUE_OUT_OF_RANGE = "E0207", "input_value_out_of_range",
        "A deadzone is outside 0.0..1.0 (1.0 excluded), or a scale is not a finite number, or neg and pos are the same key.",
        "Use deadzone 0.0..0.99, a finite scale, and two different keys for a key axis.";
    RECORDING_INVALID = "E0208", "recording_invalid",
        "The input recording is malformed, has an unsupported version, or names an action or axis the bindings lack.",
        "Record again with the current bindings, or load the bindings file the recording was made with.";
    RECORDING_FILE_FAILED = "E0209", "recording_file_failed",
        "The input recording file could not be read or written.",
        "Check the path, permissions and free disk space.";
    GAMEPAD_UNAVAILABLE = "E0210", "gamepad_unavailable",
        "The gamepad backend (gilrs) could not start. Keyboard and mouse still work.",
        "Check that udev is available and /dev/input is readable by this user, or continue without a gamepad.";
    SYSTEM_RATE_INVALID = "E0300", "system_rate_invalid",
        "A system requested Hz(0), Hz above 60, or mismatched Rate::Event and its registration method.",
        "Use Rate::EveryStep or Rate::Hz(1..=60) with add_system, and Rate::Event with add_event_system.";
    SYSTEM_SPEC_INVALID = "E0301", "system_spec_invalid",
        "A system declared an empty name, budget_us of 0, or bound an event system to a zero-capacity queue.",
        "Give SystemSpec a non-empty name, budget_us >= 1, and an EventQueue with capacity >= 1.";
    SYSTEM_NAME_DUPLICATE = "E0302", "system_name_duplicate",
        "Two systems with the same SystemSpec::name were registered in one scheduler.",
        "Give every registered system a unique name so timing reports and budgets.ron stay unambiguous.";
    BUDGET_FILE_UNREADABLE = "E0303", "budget_file_unreadable",
        "The budgets.ron override file could not be opened or read.",
        "Check the path and permissions of budgets.ron, or pass None when no override file is used.";
    BUDGET_FILE_INVALID = "E0304", "budget_file_invalid",
        "budgets.ron is not a valid RON map of unique system names to integer microsecond budgets.",
        "Fix the RON syntax or duplicate key. Expected format: { \"door\": 80, \"patrol\": 200 }.";
    BUDGET_UNKNOWN_SYSTEM = "E0305", "budget_unknown_system",
        "budgets.ron names a system that is not registered in the scheduler.",
        "Use one of the registered system names shown in sınır, or delete the stale entry from budgets.ron.";
    BUDGET_VALUE_INVALID = "E0306", "budget_value_invalid",
        "A budget override in budgets.ron is zero, negative, or exceeds u32::MAX microseconds.",
        "Use an integer microsecond budget of at least 1 (a 60 Hz step is 16667 us).";
    GPU_OUT_OF_MEMORY = "E0400", "gpu_out_of_memory",
        "No matching Vulkan memory type exists, or the GPU allocator / shared geometry buffer ran out of space.",
        "Destroy unused meshes and textures, make assets smaller, or raise max_vertices / max_indices in RenderConfig.";
    INVALID_MESH_DATA = "E0401", "invalid_mesh_data",
        "Mesh creation received empty vertices/indices, an index count not divisible by 3, or an out-of-bounds vertex index.",
        "Pass at least one triangle, and only indices below the vertex count.";
    INVALID_TEXTURE_DATA = "E0402", "invalid_texture_data",
        "Texture array creation received zero dimensions/layers, exceeded GPU limits, or had a mismatched RGBA8 byte length.",
        "Pass non-zero width/height/layers within GPU limits and width * height * layers * 4 RGBA8 bytes.";
    INVALID_MATERIAL = "E0403", "invalid_material",
        "Material referenced a stale TextureArrayHandle or a layer index outside the texture array.",
        "Use a live TextureArrayHandle and a 0-based layer index below texture_array.layers.";
    RESOURCE_POOL_FULL = "E0404", "resource_pool_full",
        "A fixed render pool (meshes, texture arrays, materials) or draw/instance buffer reached capacity.",
        "Destroy unused resources, or raise the limit in RenderConfig (draw list: DrawList::with_capacity).";
    PIPELINE_AFTER_LOAD = "E0405", "pipeline_created_after_load",
        "Code tried to create a graphics pipeline after loading. That would stall a frame.",
        "Add it to the fixed list in Pipelines::load (engine/src/render/pipeline.rs).";
    SCREENSHOT_FAILED = "E0406", "screenshot_failed",
        "Screenshot GPU readback or PNG file encoding/writing failed.",
        "Use a writable .png path and a headless renderer. Draw at least one frame first.";
    HEADLESS_REQUIRED = "E0407", "headless_required",
        "`--frames`, `--size`, `--screenshot` and `--at` only work without a window.",
        "Add `--headless`, for example: `story-engine run --headless --frames 60 --screenshot out.png`.";
    INVALID_LIGHTING = "E0408", "invalid_lighting",
        "Environment::shadow names a light that cannot cast one, or has values out of range.",
        "Point Shadow::Light at a spot light of Environment::lights, or use Shadow::Sun. See docs/ai/lighting.md.";
    SHADER_COMPILE_FAILED = "E0410", "shader_compile_failed",
        "A custom material shader could not be compiled. The first line shows file and line.",
        "Fix the GLSL at that line. Inputs and outputs are listed in docs/ai/materials.md.";
    SHADER_LIMIT_EXCEEDED = "E0411", "shader_limit_exceeded",
        "A custom material shader reads too many textures or contains a loop.",
        "Combine textures into channels, drop reads, and write loops out by hand.";
    SHADER_FILE_INVALID = "E0412", "shader_file_invalid",
        "A compiled material shader is missing, damaged, or was made for another engine version.",
        "Compile it again: `story-engine shader FILE.glsl --out FILE.spv`.";
    SHADER_LIST_INVALID = "E0413", "shader_list_invalid",
        "RenderConfig::custom_shaders has too many entries or two with the same name.",
        "Keep at most 8 shaders with different file names.";
    SKIN_UNSUPPORTED = "E0430", "skin_unsupported",
        "The joints of a skin in a package do not form one plain hierarchy.",
        "Put joints directly below joints, all root joints below one node, and export again.";
    LEVEL_THREAD = "E0431", "level_thread_failed",
        "The system did not start the thread that loads levels.",
        "Close other programs; the process or thread limit of the system is reached.";
    SHAPE_INVALID = "E0500", "shape_invalid",
        "A sphere, capsule or box was given a size that is not finite or is too small.",
        "Sizes are in metres. Use at least 0.001 m, and a capsule height (caps included) of at least 2 * radius.";
    HULL_INVALID = "E0501", "hull_invalid",
        "A convex hull has fewer than 4 or more than 32 points, a non-finite point, or all points in one plane.",
        "Pass 4 to 32 points that enclose a volume. Simplify the collision mesh, or use a thin box for a flat part.";
    CHARACTER_CONFIG_INVALID = "E0502", "character_config_invalid",
        "A CharacterConfig value or the start position is out of range or not finite.",
        "Set the named field inside the printed range. Lengths in metres, speeds in metres per second, all positive.";
    BODY_INVALID = "E0503", "body_invalid",
        "A rigid body was described with an impossible density or more than 4 shapes.",
        "Give a density of at least 1 kg per cubic metre (wood is about 650) and at most 4 shapes per body.";
    JOINT_INVALID = "E0504", "joint_invalid",
        "A joint has a zero axis, limits outside its range, or bodies that cannot be joined, or the joint pool is full.",
        "Join two different live bodies, at least one of them dynamic. Hinge limits must contain 0 degrees and stay within 175.";
    ITEM_FILE_UNREADABLE = "E0550", "item_file_unreadable",
        "The items folder or an item file cannot be read.",
        "Check the path and permissions of items/*.ron.";
    ITEM_PARSE = "E0551", "item_parse",
        "An item file is not valid RON for the item format (syntax, unknown field, missing field).",
        "Fix the line and column shown. Format: docs/ai/items.md.";
    ITEM_UNKNOWN_NAME = "E0552", "item_unknown_name",
        "An item file uses a model, socket, clip, sound, damage kind, event or key that does not exist.",
        "Use the closest registered name shown in sınır, or register the new one.";
    ITEM_VALUE_INVALID = "E0553", "item_value_invalid",
        "A number in an item file is out of range or not finite.",
        "Set the named field inside the printed range. Metres, seconds, radians.";
    ITEM_CLIP_MISSING = "E0554", "item_clip_missing",
        "An item has no clip for an action it needs.",
        "Add draw, idle, use and holster under `clips`; a Shoot item also needs reload.";
    EXPLOSIVE_FILE_UNREADABLE = "E0560", "explosive_file_unreadable",
        "The explosives folder or an explosive file cannot be read.",
        "Check the path and permissions of explosives/*.ron.";
    EXPLOSIVE_PARSE = "E0561", "explosive_parse",
        "An explosive file is not valid RON for the explosive format (syntax, unknown field, missing field).",
        "Fix the line and column shown. Format: docs/ai/explosives.md.";
    EXPLOSIVE_UNKNOWN_NAME = "E0562", "explosive_unknown_name",
        "An explosive file uses a damage kind, particle effect, sound or story event that does not exist.",
        "Use the closest registered name shown in sınır, or register the new one.";
    EXPLOSIVE_VALUE_INVALID = "E0563", "explosive_value_invalid",
        "A number in an explosive file is out of range or not finite, or a trigger is listed twice.",
        "Set the named field inside the printed range. Metres, seconds, newton seconds.";
    AUDIO_FILE_UNREADABLE = "E0900", "audio_file_unreadable",
        "A sound file could not be opened or read.",
        "Check the path and permissions of the .wav or .ogg file.";
    AUDIO_FORMAT_UNSUPPORTED = "E0901", "audio_format_unsupported",
        "The file is not WAV or Ogg Vorbis, or uses an unsupported encoding or more than 2 channels.",
        "Convert it to WAV (PCM 8/16/24/32-bit or float32) or Ogg Vorbis, mono or stereo.";
    AUDIO_FILE_MALFORMED = "E0902", "audio_file_malformed",
        "The sound file is damaged: truncated data, inconsistent header, or undecodable packets.",
        "Export the sound again from the source. Loading never skips bad data silently.";
    AUDIO_SOUND_TOO_LARGE = "E0903", "audio_sound_too_large",
        "A sound decodes to more than 16777216 samples (64 MB), too big to keep in memory.",
        "Stream it (Audio::stream_file) instead of loading it, or shorten it.";
    AUDIO_DEVICE_UNAVAILABLE = "E0904", "audio_device_unavailable",
        "No usable audio output device could be opened. The engine runs on the null output.",
        "Check the sound server (PipeWire/PulseAudio/ALSA) is running. The game keeps working silently meanwhile.";
    AUDIO_DEVICE_LOST = "E0905", "audio_device_lost",
        "The audio device disappeared while running. The engine switched to the null output.",
        "Reconnect the device and create a new Audio, or continue without sound.";
    AUDIO_STREAM_FAILED = "E0906", "audio_stream_failed",
        "A streamed sound could not be started or its decoder failed.",
        "Check the file with Audio::load_bytes for a precise decode error.";
    AUDIO_QUEUE_FULL = "E0907", "audio_queue_full",
        "The command queue to the audio thread is full; the command was dropped.",
        "Send fewer audio commands per frame, or call play less often for the same sound.";
    AUDIO_INVALID_ARGUMENT = "E0908", "audio_invalid_argument",
        "A play option or parameter is not finite or is outside its allowed range.",
        "Use volume 0..16, pitch 0.05..8, pan -1..1, occlusion 0..1, finite positions, 0 <= min_distance < max_distance.";
    STORY_PARSE = "E0600", "story_parse",
        "A story, language or script file is not valid RON for the expected schema.",
        "Fix the line and column shown. Format and field names: docs/ai/story.md.";
    STORY_DUPLICATE_ID = "E0601", "story_duplicate_id",
        "The same id, language key or config block appears twice.",
        "Rename or delete one of them.";
    STORY_UNKNOWN_FLAG = "E0602", "story_unknown_flag",
        "A flag is used but not declared in `flags`.",
        "Declare it, or fix the spelling.";
    STORY_FLAG_TYPE = "E0603", "story_flag_type",
        "A Bool flag is used as an Int flag or the reverse.",
        "Use Flag/Set for Bool flags and Is/SetInt/Add for Int flags.";
    STORY_UNKNOWN_NAME = "E0604", "story_unknown_name",
        "An item, actor, sound, camera, animation, point, event, dialogue, sequence, trigger or interactable is not declared.",
        "Declare it, or fix the spelling.";
    STORY_MISSING_TEXT = "E0605", "story_missing_text",
        "A text key has no entry in the fallback language file.",
        "Add the key to lang/<fallback>.ron.";
    STORY_MISSING_TRANSLATION = "E0606", "story_missing_translation",
        "A text key is missing in a non-fallback language. Warning only: the fallback text is shown.",
        "Add the key to that language file.";
    STORY_UNKNOWN_NODE = "E0607", "story_unknown_node",
        "`next` names a node that is not in the same dialogue.",
        "Fix the node id.";
    STORY_UNREACHABLE_NODE = "E0608", "story_unreachable_node",
        "No `next`, branch or choice leads to this node.",
        "Link to it or delete it.";
    STORY_NO_EXIT = "E0609", "story_no_exit",
        "A dialogue has no nodes, or a node can only lead into an endless loop.",
        "Give some path a node or choice without `next`.";
    STORY_CHOICES_MAY_BE_EMPTY = "E0610", "story_choices_may_be_empty",
        "Every choice of a node has `when` or `once`, so the player can be left with nothing to pick.",
        "Add one choice without `when` and `once`.";
    STORY_BAD_VALUE = "E0611", "story_bad_value",
        "A number, shape or field combination is out of range.",
        "Use a value inside the range shown in sınır.";
    STORY_PLACEHOLDER = "E0612", "story_placeholder",
        "A `{name}` in a text is not a `texts` name or an Int flag.",
        "Declare the name, fix the spelling, or remove the braces.";
    STORY_FILE_UNREADABLE = "E0613", "story_file_unreadable",
        "A story directory or file could not be read.",
        "Pass a directory with *.ron files and a lang/ folder.";
    STORY_ACTION_LOOP = "E0614", "story_action_loop",
        "One step ran more than max_actions_per_step actions, usually flag triggers or dialogue nodes calling each other. Raised at run time.",
        "Break the cycle, or give a trigger no `repeat`.";
    STORY_SAVE_MISMATCH = "E0615", "story_save_mismatch",
        "The save names something the story no longer has, or a sequence changed.",
        "List the old name in `renamed: [(\"old\", \"new\")]` or `removed: [\"old\"]`.";
    STORY_SAVE_VERSION = "E0616", "story_save_version",
        "The save was written by another save format version.",
        "Start from a new save.";
    STORY_LIMIT = "E0617", "story_limit",
        "A fixed story capacity was exceeded.",
        "Use fewer names, queued sequences or cascading triggers.";
    STORY_SCRIPT = "E0618", "story_script",
        "A headless playthrough script failed.",
        "Check the command named in the message against the transcript above it.";
    ANIM_BONES = "E0650", "animation_bone_count", "Skeleton exceeds the bone budget or is empty.", "Use 1 to 48 bones.";
    ANIM_PARENT = "E0651", "animation_parent", "Parent index is invalid or cyclic.", "Sort parents before children.";
    ANIM_BONE = "E0652", "animation_bone", "Invalid bone or socket data.", "Use unique names, valid indices, finite transforms and unit rotations.";
    ANIM_CLIP = "E0653", "animation_clip", "Invalid animation clip.", "Use positive duration, ordered finite keys in range and unit rotations.";
    ANIM_FILE = "E0654", "animation_file", "Character file cannot be read or parsed.", "Check file path and RON syntax.";
    ANIM_ACTION = "E0655", "animation_action", "Invalid character action or marker.", "Check names, timing, speed and duplicates.";
    ANIM_NAME = "E0656", "animation_name", "Unknown clip or event.", "Use a registered name shown in sınır.";
    PACK_INPUT_UNREADABLE = "E0700", "pack_input_unreadable",
        "A glTF, buffer, image or package file could not be read, is too large, or points outside its folder.",
        "Keep buffers and images inside the folder of the .gltf, or export a single .glb.";
    GLTF_INVALID = "E0701", "gltf_invalid",
        "The glTF is malformed or uses something the packer cannot read (sparse accessor, non-triangle primitive, data outside a buffer).",
        "Export again as glTF 2.0 with triangulated meshes.";
    IMAGE_INVALID = "E0702", "image_invalid",
        "A texture image is not a readable PNG or JPEG.",
        "Save it again as PNG or JPEG.";
    TEXTURE_SIZE = "E0703", "texture_size",
        "A texture is not a power of two or is larger than its budget.",
        "Use a power of two within the active profile limit. Mark large surfaces detail_texture=true.";
    TRIANGLE_BUDGET = "E0704", "triangle_budget",
        "An object has more triangles than the budget of its kind.",
        "Decimate the mesh, or set the extras `kind` to what it really is.";
    BONE_BUDGET = "E0705", "bone_budget",
        "A skin has more than 48 bones.",
        "Remove helper and finger bones and reassign their weights.";
    MATERIAL_BUDGET = "E0706", "material_budget",
        "An object uses more than 2 materials.",
        "Combine them into one texture atlas.";
    SKELETON_MISMATCH = "E0707", "skeleton_mismatch",
        "A skin marked skeleton=humanoid lacks bones of the shared skeleton.",
        "Rename the bones to the names in pack/data/humanoid.ron.";
    EXTRAS_INVALID = "E0708", "extras_invalid",
        "A custom property has a value the packer does not accept.",
        "Use a value shown in sınır. See docs/ai/assets.md.";
    EXTRAS_UNKNOWN = "E0709", "extras_unknown",
        "A custom property name is not known. Warning only: it is ignored.",
        "Fix the spelling or delete the property.";
    GEOMETRY_INVALID = "E0710", "geometry_invalid",
        "Geometry cannot be stored: bad weights, negative scale, uv out of range, or an unusable collision mesh.",
        "Apply transforms, normalise weights, keep lightmap UVs inside 0..1.";
    PACKAGE_CORRUPT = "E0711", "package_corrupt",
        "A package file has a bad header, checksum, size or reference.",
        "Pack the asset again; do not edit package files.";
    PACKAGE_VERSION = "E0712", "package_version",
        "The package was written by another format version.",
        "Pack the asset again with this engine.";
    PACKAGE_WRITE = "E0713", "package_write",
        "The package could not be written.",
        "Check the folder, permissions and free space.";
    PACK_UNSUPPORTED = "E0714", "pack_unsupported",
        "The source uses a feature that is ignored or simplified. Warning only.",
        "Remove the feature from the source to silence this.";
    PACKAGE_LIMIT = "E0715", "package_limit",
        "A package would exceed 512 MB.",
        "Split the scene into several files.";
    SCENE_OVER_BUDGET = "E0716", "scene_over_budget",
        "The whole scene has more triangles than may be visible at once. Warning only.",
        "Split it into zones or reduce detail.";
    DISPLACE_INVALID = "E0717", "displace_invalid",
        "Invalid height image, displacement setting or mesh combination.",
        "Check height, UVs and displacement settings in docs/ai/assets.md.";
    SCATTER_INVALID = "E0718", "scatter_invalid",
        "Invalid surface, prototype or scatter setting.",
        "Use a different named mesh and finite scatter settings in docs/ai/assets.md.";
    DRESS_BUDGET = "E0719", "dress_budget",
        "Generated geometry exceeds the object or scene triangle budget.",
        "Reduce the indicated setting to the reported limit.";
    BAKE_INVALID = "E0720", "bake_invalid",
        "Invalid static lighting input or zone exceeds the bake budget.",
        "Check light and grid values, lower density, or split the zone.";
    ASSET_PROFILE = "E0721", "asset_profile",
        "The asset budget profile is unreadable or unknown.",
        "Write a quoted RON string in asset-profile.ron, either \"retro\" or \"detailed\".";
    FRACTURE_INVALID = "E0800", "fracture_invalid",
        "A breakable is open, intersecting, degenerate or cannot be cut reliably.",
        "Export a closed outward-facing solid, apply scale and remove thin slivers.";
    UI_FONT = "E0850", "ui_font",
        "Font data or requested raster size is invalid, or the atlas is full.",
        "Supply an outline TTF or OTF and reduce the sizes or glyph set.";
    UI_FULL = "E0851", "ui_full",
        "The UI quad budget was exhausted.",
        "Reserve more quads at load or draw fewer items.";
    UI_PNG = "E0852", "ui_png",
        "The UI snapshot could not be written.",
        "Check the output path, dimensions and available storage.";
    FRACTURE_RECORD = "E0802", "fracture_record",
        "Invalid runtime fracture record, body or saved state.",
        "Check hulls, masses, masks, matching object order and available body slots.";
    FRACTURE_BUDGET = "E0801", "fracture_budget",
        "The pieces of a breakable exceed the triangle budget.",
        "Simplify the mesh or reduce break_pieces.";
    SAVE_DIR_UNAVAILABLE = "E0950", "save_dir_unavailable",
        "The user data directory cannot be found from the environment.",
        "Set HOME or XDG_DATA_HOME (Windows: APPDATA) to an absolute path.";
    SAVE_NAME_INVALID = "E0951", "save_name_invalid",
        "A game id or slot name could leave the save directory or is not portable.",
        "Use 1-32 of a-z 0-9 _ -, starting with a letter or digit.";
    SAVE_DAMAGED = "E0952", "save_damaged",
        "A save file is truncated, changed or missing after an interrupted write. The file is kept.",
        "Load the backup (SaveStore::load does) and tell the player.";
    SAVE_VERSION = "E0953", "save_version",
        "The save uses another file format version.",
        "Open it with the game version that wrote it, or start a new save.";
    SAVE_NOT_FOUND = "E0954", "save_not_found",
        "The slot has no save and no backup.",
        "Use SaveStore::list to see the slots.";
    SAVE_INCOMPATIBLE = "E0955", "save_incompatible",
        "The data does not match the game's save types, or would not read back (for example a NaN).",
        "Give new fields #[serde(default)]; save only finite numbers.";
    SAVE_WRITE_FAILED = "E0956", "save_write_failed",
        "A save or settings file could not be written. The previous one is unchanged.",
        "Check permissions and free disk space, then save again.";
    SAVE_QUEUE_FULL = "E0957", "save_queue_full",
        "Too many different slots are waiting to be written.",
        "Wait for SaveStore::poll before saving more slots.";
    SETTINGS_VALUE = "E0958", "settings_value",
        "A setting is unknown, badly typed or out of range. Its default is used.",
        "Fix that line of settings.ron, or delete it. See docs/ai/saves.md.";
    SETTINGS_FILE = "E0959", "settings_file",
        "settings.ron cannot be read as a map. All defaults are used.",
        "Fix the syntax. The next settings save keeps the old file as settings.ron.damaged-N.";
    NPC_FILE = "E1050", "npc_file_unreadable",
        "The npcs folder, points.ron or an NPC file cannot be read.",
        "Check the path and permissions of npcs/*.ron. points.ron must exist.";
    NPC_PARSE = "E1051", "npc_parse",
        "An NPC file or points.ron is not valid RON for the format.",
        "Fix the line and column shown. Format: docs/ai/npc.md.";
    NPC_UNKNOWN_NAME = "E1052", "npc_unknown_name",
        "An NPC file or the story uses a point, character, action or noise that does not exist.",
        "Use the closest name shown in sınır, or declare the new one.";
    NPC_VALUE = "E1053", "npc_value_invalid",
        "A value in an NPC file or points.ron is out of range or contradicts another field.",
        "Set the named field inside the printed range. Metres, seconds, radians.";
    NPC_LIMIT = "E1054", "npc_limit",
        "Too many NPCs, points or route stops.",
        "At most 16 NPC files, 128 points and 256 stops per route.";
    NPC_UNREACHABLE = "E1055", "npc_route_unreachable",
        "No chain of links joins two consecutive route stops.",
        "Add points and links around the wall, or move the stop.";
    NPC_SAVE = "E1056", "npc_save_mismatch",
        "A saved NPC state does not match the loaded npcs folder, or holds a value out of range.",
        "Load the save with the data it was made with; points and NPC names must be unchanged.";
    NPC_START = "E1057", "npc_start_blocked",
        "An NPC starts inside a wall or another solid.",
        "Move the start point into free space.";
    NPC_STUCK = "E1060", "npc_stuck",
        "An NPC made no progress for 1.5 s. It re-plans, then avoids the link, then gives up and retries.",
        "Look at the printed position: move a point or a link away from the obstacle.";
    PARTICLE_DATA = "E1000", "particle_data",
        "An effect file cannot be read or parsed.",
        "Check the path and RON syntax against docs/ai/particles.md.";
    PARTICLE_VALUE = "E1001", "particle_value",
        "A particle parameter or key curve is out of range.",
        "Use the reported range and strictly increasing key times.";
    SAVE_READ_FAILED = "E0960", "save_read_failed",
        "A save file or directory exists but cannot be read.",
        "Check permissions and the disk.";
    VEHICLE_FILE = "E1100", "vehicle_file_unreadable",
        "A vehicle, water or road file or directory cannot be read.",
        "Check the path and permissions of the .ron file or vehicles folder.";
    VEHICLE_PARSE = "E1101", "vehicle_parse",
        "A vehicle, water or road file is not valid RON for the expected schema.",
        "Fix the line and column shown. Format: docs/ai/vehicles.md.";
    VEHICLE_UNKNOWN_NAME = "E1102", "vehicle_unknown_name",
        "A vehicle uses a model, sound or part name, or the game a road tile name, that is not registered.",
        "Use the closest registered name shown in sınır, or register the new one.";
    VEHICLE_VALUE = "E1103", "vehicle_value_invalid",
        "A vehicle, water, camera or road parameter is out of range, non-finite or inconsistent.",
        "Set the named field inside the printed range. Metres, seconds, kilograms; degrees where the name ends in _deg.";
    VEHICLE_LIMIT = "E1104", "vehicle_limit",
        "A list of a vehicle, water or road file has too few or too many entries, or Bodies had no free slot.",
        "Keep the count in the printed range. A road needs two free bodies per active tile, a vehicle one.";
    VEHICLE_SAVE = "E1105", "vehicle_save_mismatch",
        "Saved vehicle, water or road state does not match the loaded definitions or contains non-finite values.",
        "Load the save with the vehicle and road data it was made with.";
    CHECK_UNRECOGNISED = "E1200", "check_unrecognised",
        "`story-engine check` cannot tell what a .ron file is from its name and folder, so nothing checked it.",
        "Put it in the folder or give it the name listed in docs/ai/assets.md under `story-engine check`.";
    CHECK_PATH = "E1201", "check_path_unreadable",
        "A path given to `story-engine check` does not exist or cannot be read.",
        "Check the path and permissions.";
    CHECK_NO_CREDITS = "E1202", "check_no_credits",
        "The game's stage.ron names no game or author, so its Credits screen only says \"Made with Story Engine\".",
        "Add `credits` with both names to data/stage.ron (docs/ai/fps.md).";
    SAVED_STATE_INVALID = "E1302", "saved_state_invalid",
        "A saved weapon, animation player or character state is damaged or was made with other data.",
        "Restore it with the items and characters it was saved with; the named fields are wrong.";
    GAME_LOAD = "E1300", "game_load_failed",
        "The game's level, character models or data lack something the game needs.",
        "Add what the message names; see game/assets/README.md for the level contract.";
}

pub struct EngineError {
    pub info: &'static ErrorInfo,
    pub subject: String,
    pub measured: String,
    pub limit: String,
}

impl EngineError {
    pub fn new(
        info: &'static ErrorInfo,
        subject: impl Into<String>,
        measured: impl Into<String>,
        limit: impl Into<String>,
    ) -> Self {
        Self { info, subject: subject.into(), measured: measured.into(), limit: limit.into() }
    }

    pub(crate) fn vulkan(call: &str, result: impl fmt::Debug) -> Self {
        Self::new(VULKAN_CALL_FAILED, call, format!("{result:?}"), "VK_SUCCESS")
    }
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{} {}  {}", self.info.code, self.info.name, self.subject)?;
        writeln!(f, "  ölçülen: {}   sınır: {}", self.measured, self.limit)?;
        writeln!(f, "  düzelt: {}", self.info.fix)?;
        write!(f, "  bilgi: story-engine explain {}", self.info.code)
    }
}

impl fmt::Debug for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl std::error::Error for EngineError {}

/// Every problem found in one go, in the order found; never empty. What data loaders and [`crate::fps::run`]
/// return, so that all mistakes of a file show at once. `?` turns a single [`EngineError`] into it.
pub struct Errors(pub Vec<EngineError>);

impl std::ops::Deref for Errors {
    type Target = [EngineError];
    fn deref(&self) -> &[EngineError] {
        &self.0
    }
}

impl From<EngineError> for Errors {
    fn from(e: EngineError) -> Self {
        Self(vec![e])
    }
}

impl From<Vec<EngineError>> for Errors {
    fn from(errors: Vec<EngineError>) -> Self {
        Self(errors)
    }
}

impl IntoIterator for Errors {
    type Item = EngineError;
    type IntoIter = std::vec::IntoIter<EngineError>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl fmt::Display for Errors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, e) in self.0.iter().enumerate() {
            write!(f, "{}{e}", if i > 0 { "\n" } else { "" })?;
        }
        Ok(())
    }
}

impl fmt::Debug for Errors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl std::error::Error for Errors {}

/// Adds the failing call name to a Vulkan result.
pub(crate) trait VkCtx<T> {
    fn ctx(self, call: &str) -> Result<T, EngineError>;
}

impl<T> VkCtx<T> for Result<T, ash::vk::Result> {
    fn ctx(self, call: &str) -> Result<T, EngineError> {
        self.map_err(|r| EngineError::vulkan(call, r))
    }
}

/// Finds a catalog entry by code, case-insensitive.
pub fn lookup(code: &str) -> Option<&'static ErrorInfo> {
    CATALOG.iter().copied().find(|e| e.code.eq_ignore_ascii_case(code))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_has_four_lines_in_fixed_order() {
        let e = EngineError::new(BAD_VALUE, "--frames", "abc", "integer >= 1");
        let s = e.to_string();
        let lines: Vec<&str> = s.lines().collect();
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0], "E0004 bad_value  --frames");
        assert!(lines[1].starts_with("  ölçülen: abc   sınır: integer >= 1"));
        assert!(lines[2].starts_with("  düzelt: "));
        assert_eq!(lines[3], "  bilgi: story-engine explain E0004");
    }

    #[test]
    fn catalog_codes_unique_and_lookup_works() {
        for (i, a) in CATALOG.iter().enumerate() {
            assert!(CATALOG[i + 1..].iter().all(|b| b.code != a.code), "duplicate {}", a.code);
        }
        assert_eq!(lookup("e0101").map(|e| e.name), Some("no_suitable_gpu"));
        assert!(lookup("E9999").is_none());
    }
}
