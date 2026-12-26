#!/usr/bin/env python3
"""Refait vendor/rquickjs-sys : la partie utile de rquickjs-sys 0.15.0 (QuickJS-NG 0.18.0), avec nos trois correctifs.

    curl -sL https://static.crates.io/crates/rquickjs-sys/rquickjs-sys-0.15.0.crate | tar xz -C <dossier>
    vendor/rquickjs-sys.py <dossier>/rquickjs-sys-0.15.0

À chaque nouvelle version de rquickjs : relancer, retirer les correctifs que QuickJS-NG aura repris, puis
`cargo update -p rquickjs` ici et dans app/src-tauri. S'arrête si un texte à corriger a changé.

`.cargo/config.toml` met cette copie à la place de celle de crates.io, pour les deux espaces de travail. Sans elle, `core` ne
compile pas : il lit `IAMAPI_PATCHES`.
"""
import pathlib
import shutil
import sys

TARGETS = ["x86_64-unknown-linux-gnu", "x86_64-pc-windows-gnu", "x86_64-pc-windows-msvc"]
# Ce que build.rs copie, et la licence.
QUICKJS = """builtin-array-fromasync.h builtin-iterator-zip-keyed.h builtin-iterator-zip.h cutils.h dtoa.c dtoa.h
libregexp-opcode.h libregexp.c libregexp.h libunicode-table.h libunicode.c libunicode.h list.h quickjs-atom.h
quickjs-c-atomics.h quickjs-opcode.h quickjs.c quickjs.h LICENSE""".split()

BOUND = "    JSBoundFunction *bf = p->u.bound_function;\n    int i;\n\n"
MISSING = "    if (!bf)\n        return;\n"
C_PATCHES = [
    # 1. `Function.prototype.bind` à court de mémoire : l'objet à moitié construit était libéré sans sa partie liée (SIGSEGV).
    (BOUND + "    JS_FreeValueRT(rt, bf->func_obj);", BOUND + MISSING + "    JS_FreeValueRT(rt, bf->func_obj);"),
    (BOUND + "    JS_MarkValue(rt, bf->func_obj, mark_func);", BOUND + MISSING + "    JS_MarkValue(rt, bf->func_obj, mark_func);"),
    (
        "    arg_count = max_int(0, argc - 1);\n    bf = js_malloc(",
        "    arg_count = max_int(0, argc - 1);\n    p->u.bound_function = NULL;\n    bf = js_malloc(",
    ),
    # 2. Windows : le décalage rendu était celui d'aujourd'hui, donc faux d'une heure pour une date de l'autre saison.
    (
        """    DWORD r;
    TIME_ZONE_INFORMATION t;
    r = GetTimeZoneInformation(&t);
    if (r == TIME_ZONE_ID_INVALID)
        return 0;
    if (r == TIME_ZONE_ID_DAYLIGHT)
         return (int)(t.Bias + t.DaylightBias);
    return (int)t.Bias;
""",
        """    const int64_t epoch = 11644473600000LL; /* de 1601 à 1970, en ms */
    ULARGE_INTEGER utc, local;
    FILETIME ft;
    SYSTEMTIME st, lt;
    if (time < -epoch || time > 253402300799999LL)
        return 0;
    utc.QuadPart = (ULONGLONG)(time + epoch) * 10000;
    ft.dwLowDateTime = utc.LowPart;
    ft.dwHighDateTime = utc.HighPart;
    if (!FileTimeToSystemTime(&ft, &st) || !SystemTimeToTzSpecificLocalTimeEx(NULL, &st, &lt) || !SystemTimeToFileTime(&lt, &ft))
        return 0;
    local.LowPart = ft.dwLowDateTime;
    local.HighPart = ft.dwHighDateTime;
    return (int)(((int64_t)utc.QuadPart - (int64_t)local.QuadPart) / 600000000);
""",
    ),
    # 3. Un nom de plus de 63 octets, ou un message de plus de 255, était cité coupé : un secret n'y était plus reconnu, donc pas masqué.
    (
        """                utf8_encode_buf16(buf, buf_size, str16(str), str->len);
            } else {
                utf8_encode_buf8(buf, buf_size, str8(str), str->len);
            }
""",
        """                len = utf8_encode_buf16(buf, buf_size, str16(str), str->len);
            } else {
                len = utf8_encode_buf8(buf, buf_size, str8(str), str->len);
            }
            if (len >= (size_t)buf_size)
                snprintf(buf, buf_size, "\\xE2\\x80\\xA6"); /* … */
""",
    ),
    (
        "            JSString *str = p;\n            if (str->is_wide_char) {\n                /* encode surrogates correctly */\n",
        "            JSString *str = p;\n            size_t len;\n            if (str->is_wide_char) {\n                /* encode surrogates correctly */\n",
    ),
    (
        "    vsnprintf(buf, sizeof(buf), fmt, ap);\n    return JS_MakeError2(",
        """    if (vsnprintf(buf, sizeof(buf), fmt, ap) >= (int)sizeof(buf))
        snprintf(buf, sizeof(buf), "%.*s\\xE2\\x80\\xA6", (int)strcspn(fmt, "%"), fmt); /* … */
    return JS_MakeError2(""",
    ),
]
WATCHED = '    println!("cargo:rerun-if-env-changed=CARGO_CFG_SANITIZE");\n'
BUILD_PATCHES = [
    # Sans quoi un correctif ajouté ici resterait sans effet là où QuickJS est déjà compilé.
    (WATCHED, WATCHED + '    // Ajouté par IamApi.\n    println!("cargo:rerun-if-changed=quickjs");\n'),
]
RUST_PATCHES = [
    (
        "use ::core::ptr;\n",
        "use ::core::ptr;\n\n/// Ajouté par IamApi : prouve à la compilation que cette copie corrigée est bien employée.\npub const IAMAPI_PATCHES: u32 = 3;\n",
    )
]


def patch(path: pathlib.Path, patches: list[tuple[str, str]]) -> None:
    text = path.read_text()
    for old, new in patches:
        if text.count(old) != 1:
            sys.exit(f"{path.name} : {text.count(old)} occurrences au lieu d'une : {old[:60]!r}")
        text = text.replace(old, new)
    path.write_text(text)


source = pathlib.Path(sys.argv[1])
copy = pathlib.Path(__file__).with_suffix("")
shutil.rmtree(copy, ignore_errors=True)
shutil.copytree(source / "src/inlines", copy / "src/inlines")
files = ["Cargo.toml", "build.rs", "quickjs.bind.h", "src/lib.rs"]
files += [f"src/bindings/{target}.rs" for target in TARGETS] + [f"quickjs/{name}" for name in QUICKJS]
for name in files:
    (copy / name).parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source / name, copy / name)
patch(copy / "quickjs/quickjs.c", C_PATCHES)
patch(copy / "build.rs", BUILD_PATCHES)
patch(copy / "src/lib.rs", RUST_PATCHES)
