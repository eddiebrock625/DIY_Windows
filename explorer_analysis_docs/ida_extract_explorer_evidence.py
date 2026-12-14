import json
import os
import traceback

import ida_auto
import ida_bytes
import ida_entry
import ida_funcs
import ida_ida
import ida_nalt
import ida_name
import ida_segment
import ida_xref
import idautils
import idc


OUTPUT_PATH = r"D:\DIY_windows\explorer_analysis_docs\ida_evidence_19041_4522.json"


def hex_ea(value):
    return None if value is None else f"0x{value:X}"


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
        "name": ida_name.get_name(func.start_ea) or None,
    }


def disassembly(start_ea, instruction_limit=80):
    rows = []
    ea = start_ea
    for _ in range(instruction_limit):
        if ea == idc.BADADDR:
            break
        line = idc.generate_disasm_line(ea, 0)
        if line:
            rows.append({"address": hex_ea(ea), "text": line})
        next_ea = idc.next_head(ea)
        if next_ea == idc.BADADDR or next_ea <= ea:
            break
        ea = next_ea
    return rows


def decompile_function(ea):
    try:
        import ida_hexrays

        cfunc = ida_hexrays.decompile(ea)
        if cfunc is None:
            return None
        return str(cfunc)
    except Exception as exc:
        return f"<decompilation unavailable: {exc}>"


def import_table():
    modules = []
    for module_index in range(ida_nalt.get_import_module_qty()):
        module = {
            "index": module_index,
            "name": ida_nalt.get_import_module_name(module_index),
            "symbols": [],
        }

        def callback(ea, name, ordinal):
            module["symbols"].append(
                {"address": hex_ea(ea), "name": name, "ordinal": ordinal}
            )
            return True

        ida_nalt.enum_import_names(module_index, callback)
        modules.append(module)
    return modules


def entry_points():
    rows = []
    for index in range(ida_entry.get_entry_qty()):
        ordinal = ida_entry.get_entry_ordinal(index)
        ea = ida_entry.get_entry(ordinal)
        row = {
            "index": index,
            "ordinal": ordinal,
            "address": hex_ea(ea),
            "name": ida_entry.get_entry_name(ordinal) or ida_name.get_name(ea) or None,
            "function": function_record(ea),
            "disassembly": disassembly(ea, 40),
            "pseudocode": decompile_function(ea),
        }
        rows.append(row)
    return rows


KEY_TERMS = (
    "/FACTORY",
    "/ROOT",
    "/SELECT",
    "/SEPARATE",
    "Shell_TrayWnd",
    "Progman",
    "CabinetWClass",
    "TaskbarCreated",
    "SHELLHOOK",
    "TrayNotifyWnd",
)


def key_string_xrefs():
    results = []
    strings = idautils.Strings()
    strings.setup(minlen=4)
    seen = set()
    for item in strings:
        value = str(item)
        upper = value.upper()
        matched = [term for term in KEY_TERMS if term.upper() in upper]
        if not matched:
            continue
        key = (int(item.ea), value)
        if key in seen:
            continue
        seen.add(key)
        refs = []
        for xref in idautils.XrefsTo(item.ea, 0):
            ref = function_record(xref.frm)
            ref["xref_from"] = hex_ea(xref.frm)
            ref["xref_type"] = int(xref.type)
            refs.append(ref)
        results.append(
            {
                "address": hex_ea(int(item.ea)),
                "value": value,
                "matched_terms": matched,
                "xrefs": refs,
            }
        )
    return results


def segment_table():
    rows = []
    for ea in idautils.Segments():
        seg = ida_segment.getseg(ea)
        rows.append(
            {
                "name": ida_segment.get_segm_name(seg),
                "start": hex_ea(seg.start_ea),
                "end": hex_ea(seg.end_ea),
                "size": seg.end_ea - seg.start_ea,
            }
        )
    return rows


def main():
    function_addresses = list(idautils.Functions())
    named_functions = []
    for ea in function_addresses:
        name = ida_name.get_name(ea)
        if name and not name.startswith("sub_"):
            named_functions.append({"address": hex_ea(ea), "name": name})

    evidence = {
        "schema": 1,
        "input_file": ida_nalt.get_input_file_path(),
        "root_filename": ida_nalt.get_root_filename(),
        "image_base": hex_ea(ida_nalt.get_imagebase()),
        "is_64bit": bool(ida_ida.inf_is_64bit()),
        "auto_analysis_state": int(ida_auto.get_auto_state()),
        "function_count": len(function_addresses),
        "named_function_count": len(named_functions),
        "named_functions_sample": named_functions[:1000],
        "segments": segment_table(),
        "entries": entry_points(),
        "imports": import_table(),
        "key_string_xrefs": key_string_xrefs(),
    }

    os.makedirs(os.path.dirname(OUTPUT_PATH), exist_ok=True)
    with open(OUTPUT_PATH, "w", encoding="utf-8") as stream:
        json.dump(evidence, stream, ensure_ascii=False, indent=2)

    print(f"Explorer evidence written to {OUTPUT_PATH}")


try:
    main()
except Exception:
    with open(OUTPUT_PATH + ".error.txt", "w", encoding="utf-8") as stream:
        stream.write(traceback.format_exc())
    raise
