import json
import os
import traceback

import ida_auto
import ida_bytes
import ida_funcs
import ida_kernwin
import ida_name
import ida_nalt
import ida_segment
import idautils
import idc


OUTPUT_PATH = r"D:\DIY_windows\explorer_analysis_docs\ida_shell_tray_round5_19041_4522.json"


# Fixed targets recovered by the prior four passes. This pass follows callback
# and data-pointer relationships that are invisible in an import-only scan.
TARGETS = {
    0x140234A70: "parse_shared_idlist_descriptor",
    0x140234B6C: "clone_pidl_from_shared_block",
    0x140234BC4: "release_idlist_command_resources",
    0x140087568: "SHCreateDesktop_wrapper",
    0x140087628: "desktop_and_tray_precondition",
    0x1400876D8: "desktop_state_initializer",
    0x1400878DC: "desktop_service_factory",
    0x14008EBA0: "installed_shell_callback",
    0x14002C5B0: "tray_init_callback_thunk",
    0x14002C5BC: "tray_initialization",
    0x14002D5F8: "tray_initialization_continuation",
    0x14002E1F8: "Shell_TrayWnd_creation",
    0x14007A880: "SHCreateThread_worker",
    0x140060830: "EnumWindows_taskband_callback",
    0x140061250: "task_window_acceptance",
    0x14004DF2C: "task_window_insertion_or_update",
    0x1400249F8: "pinned_item_reconciliation",
    0x14005F0E0: "window_band_classification_helper",
}


DATA_REGIONS = {
    0x1404348C8: (0x100, "SHCreateDesktop_parameter_block"),
    0x140434820: (0xB0, "desktop_tray_thread_context"),
    0x14043A980: (0xA0, "tray_init_data_reference_neighborhood"),
}


def hex_ea(value):
    return None if value is None else "0x%X" % int(value)


def segment_record(ea):
    segment = ida_segment.getseg(ea)
    if not segment:
        return None
    return {
        "name": ida_segment.get_segm_name(segment),
        "start": hex_ea(segment.start_ea),
        "end": hex_ea(segment.end_ea),
        "permissions": int(segment.perm),
    }


def function_record(ea):
    func = ida_funcs.get_func(ea)
    if not func:
        return {
            "address": hex_ea(ea),
            "function_start": None,
            "name": ida_name.get_name(ea) or None,
            "segment": segment_record(ea),
        }
    return {
        "address": hex_ea(ea),
        "function_start": hex_ea(func.start_ea),
        "function_end": hex_ea(func.end_ea),
        "size": func.end_ea - func.start_ea,
        "name": ida_name.get_name(func.start_ea) or None,
        "segment": segment_record(func.start_ea),
    }


def xrefs_to(ea):
    rows = []
    seen = set()
    for xref in idautils.XrefsTo(ea, 0):
        key = (xref.frm, xref.type)
        if key in seen:
            continue
        seen.add(key)
        owner = ida_funcs.get_func(xref.frm)
        rows.append({
            "from": hex_ea(xref.frm),
            "type": int(xref.type),
            "is_code": bool(xref.iscode),
            "instruction": idc.generate_disasm_line(xref.frm, 0) or "",
            "owner": function_record(owner.start_ea if owner else xref.frm),
            "segment": segment_record(xref.frm),
        })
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
        code_targets = list(idautils.CodeRefsFrom(item_ea, 0))
        data_targets = list(idautils.DataRefsFrom(item_ea))
        targets = code_targets + data_targets
        if not targets:
            rows.append({
                "call_site": hex_ea(item_ea),
                "instruction": idc.generate_disasm_line(item_ea, 0) or "",
                "target": None,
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
                "instruction": idc.generate_disasm_line(item_ea, 0) or "",
                "target": hex_ea(target),
                "target_name": ida_name.get_name(target) or None,
                "target_function": function_record(target),
                "indirect": target in data_targets,
            })
    return rows


def address_references_from(ea):
    """Collect non-call operands, including LEA callback arguments."""
    func = ida_funcs.get_func(ea)
    if not func:
        return []
    rows = []
    seen = set()
    for item_ea in idautils.FuncItems(func.start_ea):
        if idc.print_insn_mnem(item_ea).lower() == "call":
            continue
        targets = list(idautils.CodeRefsFrom(item_ea, 0)) + list(idautils.DataRefsFrom(item_ea))
        for target in targets:
            key = (item_ea, target)
            if key in seen:
                continue
            seen.add(key)
            rows.append({
                "site": hex_ea(item_ea),
                "instruction": idc.generate_disasm_line(item_ea, 0) or "",
                "target": hex_ea(target),
                "target_name": ida_name.get_name(target) or None,
                "target_function": function_record(target),
                "target_segment": segment_record(target),
            })
    return rows


def disassembly_for_function(ea, instruction_limit=4000):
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
            "bytes": (ida_bytes.get_bytes(item_ea, idc.get_item_size(item_ea)) or b"").hex(),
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


def read_possible_string(pointer):
    if not ida_segment.getseg(pointer):
        return None
    try:
        raw = idc.get_strlit_contents(pointer, -1, idc.STRTYPE_C_16)
        if raw:
            value = raw.decode("utf-16le", errors="replace") if isinstance(raw, bytes) else str(raw)
            return {"type": "utf16", "value": value}
        raw = idc.get_strlit_contents(pointer, -1, idc.STRTYPE_C)
        if raw:
            value = raw.decode("utf-8", errors="replace") if isinstance(raw, bytes) else str(raw)
            return {"type": "ascii", "value": value}
    except Exception:
        pass
    return None


def pointer_record(slot, value):
    result = {
        "slot": hex_ea(slot),
        "value": hex_ea(value),
        "slot_name": ida_name.get_name(slot) or None,
        "value_name": ida_name.get_name(value) or None,
        "value_segment": segment_record(value),
        "value_function": None,
        "value_string": None,
        "slot_xrefs": xrefs_to(slot),
    }
    func = ida_funcs.get_func(value)
    if func and func.start_ea == value:
        result["value_function"] = function_record(value)
    else:
        result["value_string"] = read_possible_string(value)
    return result


def data_region_record(start, size, role):
    raw = ida_bytes.get_bytes(start, size) or b""
    qwords = []
    for offset in range(0, size - 7, 8):
        slot = start + offset
        value = ida_bytes.get_qword(slot)
        row = pointer_record(slot, value)
        row["offset"] = "0x%X" % offset
        row["low_dword"] = "0x%08X" % ida_bytes.get_dword(slot)
        row["high_dword"] = "0x%08X" % ida_bytes.get_dword(slot + 4)
        qwords.append(row)
    region_xrefs = []
    for offset in range(size):
        target = start + offset
        for row in xrefs_to(target):
            row["target"] = hex_ea(target)
            row["target_offset"] = "0x%X" % offset
            region_xrefs.append(row)
    return {
        "role": role,
        "start": hex_ea(start),
        "size": size,
        "segment": segment_record(start),
        "raw_hex": raw.hex(),
        "qwords": qwords,
        "all_xrefs_into_region": region_xrefs,
    }


def collect_target(requested_ea, role):
    func = ida_funcs.get_func(requested_ea)
    start = func.start_ea if func else requested_ea
    pseudocode, error = decompile_function(start)
    return {
        "requested_address": hex_ea(requested_ea),
        "role": role,
        "function": function_record(start),
        "xrefs_to": xrefs_to(start),
        "direct_calls": direct_calls_from(start),
        "address_references": address_references_from(start),
        "pseudocode": pseudocode,
        "decompile_error": error,
        "disassembly": disassembly_for_function(start),
    }


def discover_function_pointers(regions):
    discovered = {}
    for region in regions:
        for row in region["qwords"]:
            function = row.get("value_function")
            if function and function.get("function_start"):
                ea = int(function["function_start"], 16)
                if ea not in TARGETS:
                    discovered[ea] = "function_pointer_in_%s_at_%s" % (
                        region["role"], row["offset"])
    return discovered


def main():
    ida_auto.auto_wait()
    regions = [data_region_record(start, size, role)
               for start, (size, role) in DATA_REGIONS.items()]
    all_targets = dict(TARGETS)
    all_targets.update(discover_function_pointers(regions))

    targets = []
    seen = set()
    for requested_ea, role in all_targets.items():
        func = ida_funcs.get_func(requested_ea)
        start = func.start_ea if func else requested_ea
        if start in seen:
            continue
        seen.add(start)
        targets.append(collect_target(requested_ea, role))

    evidence = {
        "schema": 5,
        "input_file": ida_nalt.get_input_file_path(),
        "image_base": hex_ea(ida_nalt.get_imagebase()),
        "auto_analysis_state": int(ida_auto.get_auto_state()),
        "fixed_target_count": len(TARGETS),
        "resolved_target_count": len(targets),
        "decompiled_target_count": sum(1 for row in targets if row["pseudocode"]),
        "data_regions": regions,
        "targets": targets,
    }
    os.makedirs(os.path.dirname(OUTPUT_PATH), exist_ok=True)
    with open(OUTPUT_PATH, "w", encoding="utf-8") as stream:
        json.dump(evidence, stream, ensure_ascii=False, indent=2)
    print("Explorer shell/tray round 5 evidence written to %s" % OUTPUT_PATH)
    print("Resolved %d targets and decompiled %d" % (
        evidence["resolved_target_count"], evidence["decompiled_target_count"]))
    print("Dumped %d data regions" % len(regions))


try:
    with ida_kernwin.disabled_script_timeout_t():
        main()
except Exception:
    with open(OUTPUT_PATH + ".error.txt", "w", encoding="utf-8") as stream:
        stream.write(traceback.format_exc())
    raise
