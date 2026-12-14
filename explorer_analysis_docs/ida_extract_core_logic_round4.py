import json
import os
import traceback

import ida_auto
import ida_funcs
import ida_idaapi
import ida_kernwin
import ida_name
import ida_nalt
import idautils
import idc


OUTPUT_PATH = r"D:\DIY_windows\explorer_analysis_docs\ida_core_logic_round4_19041_4522.json"


TARGETS = {
    0x1400AA63C: "process_mode_parser",
    0x140006B44: "command_argument_tokenizer",
    0x140234B30: "shared_idlist_decoder",
    0x1402349D8: "root_argument_expander",
    0x140025F44: "com_initialization_helper",
    0x140087628: "desktop_creation_precondition",
    0x14002BF38: "taskband_change_notification_registration",
    0x14002B078: "task_list_object_creation",
    0x14002EEFC: "taskband_object_creation",
    0x14002E33C: "taskbar_creation_finalizer",
    0x14007DD80: "shared_shell_window_procedure",
    0x1400806C0: "show_desktop_button_window_procedure",
    0x140092780: "hidden_shell_window_class_registration",
    0x14002B9C0: "icon_container_factory",
    0x14002BE08: "icon_container_post_init",
    0x140026D70: "async_taskband_icon_callback",
    0x140031268: "taskband_child_initialization_1",
    0x140031418: "taskband_child_initialization_2",
    0x140033100: "taskband_change_notification_setup",
    0x1402AF630: "taskbar_iconic_app_window_creation",
    0x1402DF4DC: "private_dwm_thumbnail_registration",
}


def hex_ea(value):
    return None if value is None else "0x%X" % int(value)


def function_record(ea):
    func = ida_funcs.get_func(ea)
    if not func:
        return {
            "address": hex_ea(ea),
            "function_start": None,
            "name": ida_name.get_name(ea) or None,
        }
    return {
        "address": hex_ea(ea),
        "function_start": hex_ea(func.start_ea),
        "function_end": hex_ea(func.end_ea),
        "size": func.end_ea - func.start_ea,
        "name": ida_name.get_name(func.start_ea) or None,
    }


def callers_of(ea):
    rows = []
    seen = set()
    for xref in idautils.XrefsTo(ea, 0):
        key = (xref.frm, xref.type)
        if key in seen:
            continue
        seen.add(key)
        row = function_record(xref.frm)
        row["xref_from"] = hex_ea(xref.frm)
        row["xref_type"] = int(xref.type)
        rows.append(row)
    return rows


def direct_calls_from(ea):
    func = ida_funcs.get_func(ea)
    if not func:
        return []
    rows = []
    seen = set()
    for item_ea in idautils.FuncItems(func.start_ea):
        if idc.print_insn_mnem(item_ea).lower() != "call":
            continue
        targets = list(idautils.CodeRefsFrom(item_ea, 0)) + list(idautils.DataRefsFrom(item_ea))
        if not targets:
            rows.append({
                "call_site": hex_ea(item_ea),
                "target": None,
                "target_name": None,
                "indirect": True,
            })
            continue
        for target in targets:
            key = (item_ea, target)
            if key in seen:
                continue
            seen.add(key)
            rows.append({
                "call_site": hex_ea(item_ea),
                "target": hex_ea(target),
                "target_name": ida_name.get_name(target) or None,
                "target_function": function_record(target),
                "indirect": target in list(idautils.DataRefsFrom(item_ea)),
            })
    return rows


def disassembly_for_function(ea, instruction_limit=2500):
    func = ida_funcs.get_func(ea)
    if not func:
        return []
    rows = []
    for index, item_ea in enumerate(idautils.FuncItems(func.start_ea)):
        if index >= instruction_limit:
            rows.append({"truncated": True, "instruction_limit": instruction_limit})
            break
        rows.append({
            "address": hex_ea(item_ea),
            "text": idc.generate_disasm_line(item_ea, 0) or "",
        })
    return rows


def decompile_function(ea):
    try:
        import ida_hexrays

        cfunc = ida_hexrays.decompile(ea)
        if cfunc is None:
            return None, "Hex-Rays returned no cfunc"
        return str(cfunc), None
    except Exception as exc:
        return None, "%s: %s" % (type(exc).__name__, exc)


def collect_targets():
    rows = []
    seen = set()
    for requested_ea, role in TARGETS.items():
        func = ida_funcs.get_func(requested_ea)
        start = func.start_ea if func else requested_ea
        if start in seen:
            continue
        seen.add(start)
        pseudocode, error = decompile_function(start)
        rows.append({
            "requested_address": hex_ea(requested_ea),
            "role": role,
            "function": function_record(start),
            "callers": callers_of(start),
            "direct_calls": direct_calls_from(start),
            "pseudocode": pseudocode,
            "decompile_error": error,
            "disassembly": disassembly_for_function(start),
        })
    return rows


def main():
    targets = collect_targets()
    evidence = {
        "schema": 4,
        "input_file": ida_nalt.get_input_file_path(),
        "image_base": hex_ea(ida_nalt.get_imagebase()),
        "auto_analysis_state": int(ida_auto.get_auto_state()),
        "requested_target_count": len(TARGETS),
        "resolved_target_count": len(targets),
        "decompiled_target_count": sum(1 for row in targets if row["pseudocode"]),
        "targets": targets,
    }
    os.makedirs(os.path.dirname(OUTPUT_PATH), exist_ok=True)
    with open(OUTPUT_PATH, "w", encoding="utf-8") as stream:
        json.dump(evidence, stream, ensure_ascii=False, indent=2)
    print("Explorer core logic evidence written to %s" % OUTPUT_PATH)
    print("Resolved %d targets and decompiled %d" % (
        evidence["resolved_target_count"],
        evidence["decompiled_target_count"],
    ))


try:
    with ida_kernwin.disabled_script_timeout_t():
        main()
except Exception:
    with open(OUTPUT_PATH + ".error.txt", "w", encoding="utf-8") as stream:
        stream.write(traceback.format_exc())
    raise
