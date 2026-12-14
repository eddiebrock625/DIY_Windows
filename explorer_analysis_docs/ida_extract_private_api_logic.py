import json
import os
import re
import traceback

import ida_auto
import ida_bytes
import ida_funcs
import ida_ida
import ida_idaapi
import ida_kernwin
import ida_name
import ida_nalt
import idautils
import idc


OUTPUT_PATH = r"D:\DIY_windows\explorer_analysis_docs\ida_private_api_logic_19041_4522.json"


PRIVATE_MODULES = {
    "appresolver",
    "dcomp",
    "dwmapi",
    "ninput",
    "shcore",
    "shell32",
    "twinapi",
    "user32",
    "uxtheme",
}


NAMED_PRIVATE_IMPORTS = {
    "CreateWindowInBand",
    "GetWindowBand",
    "GetWindowProcessHandle",
    "InjectKeyboardInput",
    "InjectMouseInput",
    "RegisterShellHook",
    "SHChangeNotifyRegisterThread",
    "SHCreateDesktop",
    "SHDesktopMessageLoop",
    "SHEnableServiceObject",
    "ShellDDEInit",
    "SetWindowCompositionAttribute",
    "GetWindowCompositionAttribute",
    "DwmpActivateLivePreview",
    "DwmpQueryThumbnailType",
    "DwmpRegisterThumbnail",
    "DwmGetGraphicsStreamClient",
    "DwmGetGraphicsStreamTransformHint",
    "DwmGetTransportAttributes",
}


CRITICAL_IMPORTS = {
    "CreateWindowInBand",
    "GetWindowBand",
    "RegisterShellHook",
    "SHCreateDesktop",
    "SHDesktopMessageLoop",
    "ShellDDEInit",
    "DwmpActivateLivePreview",
    "DwmpQueryThumbnailType",
    "DwmpRegisterThumbnail",
}


EXPLICIT_FUNCTIONS = {
    0x140006918: "command_line_parser",
    0x140023350: "WinMain",
    0x14002A890: "TaskbarCreated_reference",
    0x14002CB3C: "TaskBandInit_high_confidence",
    0x14002E1F8: "Shell_TrayWnd_reference_1",
    0x14002E368: "Shell_TrayWnd_reference_2",
    0x140085064: "TrayNotifyWnd_reference",
    0x140087568: "SHCreateDesktop_wrapper",
    0x140087AF0: "SHELLHOOK_reference",
    0x140090FBC: "TaskbarCreated_reference_2",
    0x1400AA950: "Progman_reference",
    0x1402ABD4C: "TaskBand_cleanup_high_confidence",
    0x140342DC0: "CabinetWClass_reference",
    0x140346804: "DWM_thumbnail_function",
}


MAX_DECOMPILED_CALLERS = 160
MAX_FUNCTION_SIZE_FOR_AUTODECOMPILE = 0x5000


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


def decompile_function(ea):
    try:
        import ida_hexrays

        cfunc = ida_hexrays.decompile(ea)
        if cfunc is None:
            return None, "Hex-Rays returned no cfunc"
        return str(cfunc), None
    except Exception as exc:
        return None, "%s: %s" % (type(exc).__name__, exc)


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


def instruction_context(ea, before=14, after=5):
    min_ea = ida_ida.inf_get_min_ea()
    max_ea = ida_ida.inf_get_max_ea()
    addresses = [ea]
    cursor = ea
    for _ in range(before):
        cursor = ida_bytes.prev_head(cursor, min_ea)
        if cursor == ida_idaapi.BADADDR:
            break
        addresses.insert(0, cursor)
    cursor = ea
    for _ in range(after):
        cursor = ida_bytes.next_head(cursor, max_ea)
        if cursor == ida_idaapi.BADADDR:
            break
        addresses.append(cursor)
    return [
        {
            "address": hex_ea(item_ea),
            "is_callsite": item_ea == ea,
            "text": idc.generate_disasm_line(item_ea, 0) or "",
        }
        for item_ea in addresses
    ]


def looks_unresolved(module_name, import_name, ordinal):
    if not import_name:
        return ordinal > 0
    normalized_module = re.sub(r"[^A-Za-z0-9]", "_", module_name or "")
    patterns = (
        r"^%s_\d+$" % re.escape(normalized_module),
        r"^__imp_%s_\d+$" % re.escape(normalized_module),
        r"^[A-Za-z0-9_]+_\d+$",
    )
    return any(re.match(pattern, import_name, re.IGNORECASE) for pattern in patterns)


def classify_import(module_name, import_name, ordinal):
    lowered = (module_name or "").lower()
    if "private" in lowered:
        return "private_contract_module"
    if import_name in NAMED_PRIVATE_IMPORTS:
        return "named_private_or_internal_api"
    if looks_unresolved(module_name, import_name, ordinal):
        return "unresolved_ordinal"
    if ordinal > 0:
        return "ordinal_export_with_known_name"
    return "named_export"


def should_collect(module_name, import_name, ordinal):
    lowered = (module_name or "").lower()
    if ordinal > 0:
        return True
    if "private" in lowered:
        return True
    if import_name in NAMED_PRIVATE_IMPORTS:
        return True
    return False


def priority_for(module_name, import_name, ordinal, category):
    score = 0
    if import_name in CRITICAL_IMPORTS:
        score += 1000
    if category == "unresolved_ordinal":
        score += 500
    if category == "private_contract_module":
        score += 400
    if (module_name or "").lower() in ("shell32", "shcore"):
        score += 200
    if ordinal > 0:
        score += 50
    return score


def collect_private_imports():
    imports = []
    caller_map = {}
    for module_index in range(ida_nalt.get_import_module_qty()):
        module_name = ida_nalt.get_import_module_name(module_index) or ""

        def callback(ea, name, ordinal):
            import_name = name or ("ordinal_%d" % ordinal)
            if not should_collect(module_name, import_name, ordinal):
                return True
            category = classify_import(module_name, import_name, ordinal)
            priority = priority_for(module_name, import_name, ordinal, category)
            xrefs = []
            for row in callers_of(ea):
                callsite = int(row["xref_from"], 16)
                row["instruction_context"] = instruction_context(callsite)
                xrefs.append(row)
                function_start = row.get("function_start")
                if function_start:
                    start = int(function_start, 16)
                    caller = caller_map.setdefault(
                        start,
                        {
                            "priority": 0,
                            "private_import_calls": [],
                        },
                    )
                    caller["priority"] = max(caller["priority"], priority)
                    caller["private_import_calls"].append(
                        {
                            "module": module_name,
                            "name": import_name,
                            "ordinal": int(ordinal),
                            "category": category,
                            "callsite": row["xref_from"],
                        }
                    )
            imports.append(
                {
                    "module": module_name,
                    "name": import_name,
                    "ordinal": int(ordinal),
                    "iat_address": hex_ea(ea),
                    "category": category,
                    "priority": priority,
                    "xrefs": xrefs,
                }
            )
            return True

        ida_nalt.enum_import_names(module_index, callback)
    imports.sort(key=lambda row: (-row["priority"], row["module"].lower(), row["ordinal"], row["name"]))
    return imports, caller_map


def collect_decompiled_functions(caller_map):
    candidates = {}
    for ea, role in EXPLICIT_FUNCTIONS.items():
        func = ida_funcs.get_func(ea)
        start = func.start_ea if func else ea
        row = candidates.setdefault(start, {"priority": 10000, "roles": [], "private_import_calls": []})
        row["priority"] = max(row["priority"], 10000)
        if role not in row["roles"]:
            row["roles"].append(role)

    for start, caller in caller_map.items():
        row = candidates.setdefault(start, {"priority": 0, "roles": [], "private_import_calls": []})
        row["priority"] = max(row["priority"], caller["priority"])
        row["private_import_calls"].extend(caller["private_import_calls"])

    ordered = sorted(candidates.items(), key=lambda item: (-item[1]["priority"], item[0]))
    results = []
    auto_decompiled = 0
    for start, metadata in ordered:
        record = function_record(start)
        is_explicit = bool(metadata["roles"])
        size = record.get("size")
        should_decompile = is_explicit or (
            auto_decompiled < MAX_DECOMPILED_CALLERS
            and size is not None
            and size <= MAX_FUNCTION_SIZE_FOR_AUTODECOMPILE
        )
        pseudocode = None
        error = None
        if should_decompile:
            pseudocode, error = decompile_function(start)
            if not is_explicit:
                auto_decompiled += 1
        else:
            error = "skipped by size/count limit"
        results.append(
            {
                "function": record,
                "priority": metadata["priority"],
                "roles": metadata["roles"],
                "private_import_calls": metadata["private_import_calls"],
                "callers": callers_of(start),
                "pseudocode": pseudocode,
                "decompile_error": error,
            }
        )
    return results


def main():
    private_imports, caller_map = collect_private_imports()
    decompiled_functions = collect_decompiled_functions(caller_map)
    evidence = {
        "schema": 3,
        "input_file": ida_nalt.get_input_file_path(),
        "image_base": hex_ea(ida_nalt.get_imagebase()),
        "auto_analysis_state": int(ida_auto.get_auto_state()),
        "private_import_count": len(private_imports),
        "private_imports": private_imports,
        "decompiled_function_count": sum(1 for row in decompiled_functions if row["pseudocode"]),
        "decompiled_functions": decompiled_functions,
    }
    os.makedirs(os.path.dirname(OUTPUT_PATH), exist_ok=True)
    with open(OUTPUT_PATH, "w", encoding="utf-8") as stream:
        json.dump(evidence, stream, ensure_ascii=False, indent=2)
    print("Explorer private API evidence written to %s" % OUTPUT_PATH)
    print("Collected %d imports and decompiled %d functions" % (
        evidence["private_import_count"],
        evidence["decompiled_function_count"],
    ))


try:
    with ida_kernwin.disabled_script_timeout_t():
        main()
except Exception:
    with open(OUTPUT_PATH + ".error.txt", "w", encoding="utf-8") as stream:
        stream.write(traceback.format_exc())
    raise
