//! The edits the installer makes to the pinned LuaJIT source before building it.
//!
//! The engine this builds is not a general-purpose LuaJIT: it is a replacement for the exact
//! Lua 5.1 the game ships, dropped in under the game's own file name. Where LuaJIT and
//! PUC-Lua 5.1 disagree about behaviour the language leaves undefined, the game's mods were
//! written against PUC's answer - so an engine that answers differently is not faster, it is
//! broken. These patches close those gaps, and nothing else.
//!
//! Each is an exact-text replacement rather than a diff, and a source that does not contain
//! the expected text is an error rather than a build that quietly drops the fix. That matters
//! most exactly when it is most likely to happen: bumping the pinned LuaJIT commit.

use std::path::Path;

use crate::error::ToolchainError;

/// One exact edit to a file in the pinned checkout's `src/`.
struct SourcePatch {
    /// Path relative to the checkout's `src/`.
    file: &'static str,
    /// What it is for, in one line, for the log.
    what: &'static str,
    /// The text as the pinned commit has it. Must appear exactly once.
    anchor: &'static str,
    /// What replaces it.
    replacement: &'static str,
    /// Text that exists only once the patch is in. How a second build knows not to look for
    /// the anchor again - the checkout is fetched once and reused, patched source and all.
    marker: &'static str,
}

/// `table.insert(t, pos, v)` measures the table by its contiguous prefix.
///
/// `#t` on a table with a hole is undefined: any index whose successor is nil is a valid
/// answer, and PUC-Lua 5.1 and LuaJIT pick different ones because their tables grow
/// differently. `table.insert` uses that number to decide how far to shift, so on a holey
/// table the two engines produce *different arrays* - not merely a different length.
///
/// Vox Populi's top panel hits this. It builds the strategic-resource icons with
///
/// ```lua
/// for resource in GameInfo.Resources() do
///   if strategic then table.insert(t, resource.StrategicPriority, resource) end
/// end
/// for i, resource in ipairs(t) do ... end
/// ```
///
/// and the resources arrive in ID order (iron first) while the priorities put horses first.
/// The first insert therefore lands at position 2 of an empty table. PUC-Lua calls that table
/// empty and inserting horses at 1 gives `{horses, iron}`; LuaJIT calls it length 2, shifts
/// iron to index 3, and the next insert overwrites iron with coal. `ipairs` then stops at the
/// hole and the panel shows one icon: horses. Iron and paper are gone entirely.
///
/// The fix is to measure the prefix - the largest `n` where `t[1..n]` are all non-nil, which
/// is the smallest valid border and the one every caller means. For a table without holes it
/// is `#t` exactly, so nothing else changes: measured against PUC-Lua 5.1 and stock LuaJIT
/// across every shape of insert, the only case whose *contents* differ is the broken one.
///
/// The JIT never sees this: its recorder (`recff_table_insert`) compiles the two-argument push
/// and refuses the three-argument form, so the interpreter's C function is the only
/// implementation there is.
const PREFIX_RELATIVE_INSERT: SourcePatch = SourcePatch {
    file: "lib_table.c",
    what: "table.insert measures the table the way Lua 5.1 does",
    anchor: "    if (nargs != 3*sizeof(TValue))
      lj_err_caller(L, LJ_ERR_TABINS);
    /* NOBARRIER: This just moves existing elements around. */
    for (n = lj_lib_checkint(L, 2); i > n; i--) {",
    replacement: "    if (nargs != 3*sizeof(TValue))
      lj_err_caller(L, LJ_ERR_TABINS);
    /* Civ 5 VP Installer: measure the contiguous prefix rather than an arbitrary border,
    ** so a table with a hole shifts the way PUC-Lua 5.1 shifts it. See patches.rs. */
    {
      cTValue *tv;
      for (i = 1; (tv = lj_tab_getint(t, i)) != NULL && !tvisnil(tv); i++) ;
    }
    /* NOBARRIER: This just moves existing elements around. */
    for (n = lj_lib_checkint(L, 2); i > n; i--) {",
    marker: "Civ 5 VP Installer: measure the contiguous prefix",
};

/// A string key lands in the hash slot PUC-Lua 5.1 gives it.
///
/// Lua 5.1 does not say in what order `next` - and so `pairs`, and the C API's `lua_next` -
/// visits a table's keys. PUC-Lua's answer for string keys is a function of the keys alone: a
/// string's slot is a hash of its characters. LuaJIT 2.1's answer is not even that. It slots a
/// string by `sid`, an ID taken from a counter that is reseeded from the operating system's
/// random source every fewer than 256 strings, so the same table built the same way iterates
/// in a different order every time the game runs.
///
/// Vox Populi depends on PUC's answer without meaning to. The game copies its API into each
/// new Lua context with `lua_next`, and the registration framework VP embeds in
/// `CvLuaSupport.cpp` watches that copy through a chain of `__newindex` listeners. The one
/// waiting after `UI` (`registrationListenerPotentiallyMatchmakingLib`) swaps itself out and
/// never stores the field that woke it, so whichever API field `lua_next` returns first is
/// lost. Under PUC-Lua that is always the same field, and not one a map script reads. Under
/// stock LuaJIT it is a draw among some seventy, and when it draws `Map`, `YieldTypes` or
/// `DirectionTypes` the map script dies part-way, no civilization gets a starting plot, and
/// the game opens on a defeat.
///
/// The fix gives `sid` the hash PUC-Lua 5.1's `luaS_newlstr` computes, so `sid & hmask` is
/// PUC's main position. Nothing needs `sid` to be unique, only immutable: every reader uses it
/// as a hash - table lookups in C, in the interpreter and in JIT-compiled code, `ir_khash`
/// (which must agree with them, and does by reading the same field), and the parser's variable
/// buckets, which compare names by pointer. The string interning table keeps LuaJIT's own
/// hash, so interning is untouched.
///
/// This alone makes the order fixed but not PUC's, because collisions still settle
/// differently. [`PUC_REHASH_ORDER`] is the other half.
const PUC_STRING_SLOTS: SourcePatch = SourcePatch {
    file: "lj_str.c",
    what: "string keys take the table slots Lua 5.1 gives them",
    anchor: "#ifndef STRID_RESEED_INTERVAL
  s->sid = g->str.id++;
#elif STRID_RESEED_INTERVAL
  if (!g->str.idreseed--) {
    uint64_t r = lj_prng_u64(&g->prng);
    g->str.id = (StrID)r;
    g->str.idreseed = (uint8_t)(r >> (64 - STRID_RESEED_INTERVAL));
  }
  s->sid = g->str.id++;
#else
  s->sid = (StrID)lj_prng_u64(&g->prng);
#endif
",
    replacement:
        "  /* Civ 5 VP Installer: hash the contents the way PUC-Lua 5.1's luaS_newlstr does, so a
  ** string lands in the table slot the shipped engine puts it in. See patches.rs. */
  {
    StrID h = (StrID)len;
    MSize step = (len >> 5) + 1, l1;
    for (l1 = len; l1 >= step; l1 -= step)
      h = h ^ ((h << 5) + (h >> 2) + (uint8_t)str[l1-1]);
    s->sid = h;
  }
",
    marker: "Civ 5 VP Installer: hash the contents the way PUC-Lua 5.1's luaS_newlstr does",
};

/// A growing table re-inserts its keys last slot first, as PUC-Lua 5.1 does.
///
/// Two keys that want the same slot cannot both have it: the second goes to the highest free
/// slot, so where keys settle depends on the order they arrive in. Growing a table re-inserts
/// every key it holds, and PUC-Lua's `resize` walks the old slots from last to first where
/// LuaJIT's `lj_tab_resize` walks them first to last. With [`PUC_STRING_SLOTS`] in but not
/// this, a table's order is the same on every run and still PUC's in only 2-10% of tables
/// (`docs/pinned-artifacts.md` §7 has the measurement), so which field the game's API copy
/// hands over first would be right by luck rather than by construction.
///
/// The rest of the insertion path - Brent's variation, the free pointer walking down, when a
/// table grows and to what size - already agrees with PUC's wherever it decides the order of
/// string keys, which is how the two edits together are enough. The one size that differs, two
/// slots where PUC makes one for a single key, holds no collision for the order to depend on.
const PUC_REHASH_ORDER: SourcePatch = SourcePatch {
    file: "lj_tab.c",
    what: "a growing table re-inserts its keys in Lua 5.1's order",
    anchor: "  if (oldhmask > 0) {  /* Reinsert pairs from old hash part. */
    global_State *g;
    uint32_t i;
    for (i = 0; i <= oldhmask; i++) {
",
    replacement: "  if (oldhmask > 0) {  /* Reinsert pairs from old hash part. */
    global_State *g;
    uint32_t i;
    /* Civ 5 VP Installer: last node first, as PUC-Lua 5.1's resize() does, so collisions
    ** settle where the shipped engine settles them. See patches.rs. */
    for (i = oldhmask+1; i-- > 0; ) {
",
    marker: "Civ 5 VP Installer: last node first, as PUC-Lua 5.1's resize() does",
};

/// Every Lua state takes LuaJIT's own allocator, whatever allocator the game passes.
///
/// The game makes its Lua states with `lua_newstate` and its own allocator, so stock LuaJIT
/// puts every allocation of every script through it. In the game under Wine that allocator is
/// many times slower than LuaJIT's, and slower the more the heap holds (measured 2026-12-11 in
/// game, Vox Populi 5.5.1 with the 64-bit patch: a million small tables 0.26 s against 0.05 s,
/// two million array writes with the collector stopped 0.19 s against 0.02 s, the main call of
/// a Lua script that builds large tables, on a Huge map, 7.0 s against 5.8 s). Lua code that
/// allocates - most of it - runs at a fraction of LuaJIT's speed, compiler or not.
///
/// The game cannot tell: it never reads the allocator back (`lua_getallocf` is not among its
/// imports), Lua frees what Lua allocated, and `lua_close` destroys the arena with the state
/// (`close_state`). Every state, and every thread of one, keeps to the arena its state made,
/// exactly as with `luaL_newstate`, which is what LuaJIT does for its own standalone states.
const INTERNAL_ALLOCATOR: SourcePatch = SourcePatch {
    file: "lj_state.c",
    what: "every Lua state takes LuaJIT's own allocator",
    anchor: "#ifndef LUAJIT_USE_SYSMALLOC
  if (allocf == LJ_ALLOCF_INTERNAL) {
",
    replacement: "#ifndef LUAJIT_USE_SYSMALLOC
  /* Civ 5 VP Installer: LuaJIT's allocator, not the game's, which is far slower.
  ** See patches.rs. */
  allocf = LJ_ALLOCF_INTERNAL;
  if (allocf == LJ_ALLOCF_INTERNAL) {
",
    marker: "Civ 5 VP Installer: LuaJIT's allocator, not the game's",
};

/// A function the game releases after its Lua state was closed is left alone.
///
/// Quitting, the game closes a Lua state first and only then destroys some of the objects of its
/// screens, each of which gives its Lua function back with `luaL_unref` on the closed state. With
/// the game's allocator that wrote into memory it still held, and nobody noticed. With LuaJIT's
/// ([`INTERNAL_ALLOCATOR`]) `lua_close` returns the memory to Windows, and the game crashed on its
/// way out whenever something else had taken the place by then (owner, 2026-12-20 and
/// 2026-12-31: `lua51_Win32.dll`, called from `CivilizationV_DX11.exe` 0x0086B24D).
///
/// So the arenas in use are listed, and `luaL_unref` first asks whether its state lies in one,
/// which reads nothing of the state itself. There is nothing to give back in a closed state.
/// With more states open than the list holds, it does as stock LuaJIT does.
const LIVE_ARENAS: SourcePatch = SourcePatch {
    file: "lj_alloc.c",
    what: "the memory of open Lua states is known",
    anchor: "void *lj_alloc_create(PRNGState *rs)\n{\n",
    replacement: "/* Civ 5 VP Installer: the arenas in use, for luaL_unref. See patches.rs. */
#define LIVE_ARENAS	256
static PVOID volatile live_arenas[LIVE_ARENAS];
static volatile LONG live_arenas_full;

static void live_arena_add(mstate m)
{
  int i;
  for (i = 0; i < LIVE_ARENAS; i++)
    if (!InterlockedCompareExchangePointer(&live_arenas[i], m, NULL)) return;
  InterlockedExchange(&live_arenas_full, 1);
}

static void live_arena_remove(mstate m)
{
  int i;
  for (i = 0; i < LIVE_ARENAS; i++)
    if (InterlockedCompareExchangePointer(&live_arenas[i], NULL, m) == m) return;
}

/* Whether p is in an arena in use, which *arena then is. 1 with no arena: not known. */
int lj_alloc_is_live(const void *p, void **arena)
{
  int i;
  *arena = NULL;
  /* The first block of an arena holds its main state, and never moves: no other state's
  ** list of blocks, which its own thread may be changing, is read for that one. */
  for (i = 0; i < LIVE_ARENAS; i++) {
    const char *m = (const char *)live_arenas[i];
    if (m && (const char *)p >= m &&
	(size_t)((const char *)p - m) < DEFAULT_GRANULARITY - 64) {
      *arena = (void *)m;
      return 1;
    }
  }
  for (i = 0; i < LIVE_ARENAS; i++) {
    mstate m = (mstate)live_arenas[i];
    msegmentptr sp;
    if (!m) continue;
    for (sp = &m->seg; sp != 0; sp = sp->next)
      if ((const char *)p >= sp->base && (const char *)p < sp->base + sp->size) {
	*arena = m;
	return 1;
      }
  }
  return live_arenas_full != 0;
}

void *lj_alloc_create(PRNGState *rs)\n{\n",
    marker: "Civ 5 VP Installer: the arenas in use, for luaL_unref.",
};

/// The other end of [`LIVE_ARENAS`]: a new arena is listed.
const LIVE_ARENA_MADE: SourcePatch = SourcePatch {
    file: "lj_alloc.c",
    what: "the memory of a new Lua state is listed",
    anchor: "(char *)mn) - TOP_FOOT_SIZE);
    return m;
",
    replacement: "(char *)mn) - TOP_FOOT_SIZE);
    live_arena_add(m);  /* Civ 5 VP Installer: see patches.rs. */
    return m;
",
    marker: "live_arena_add(m);  /* Civ 5 VP Installer: see patches.rs. */",
};

/// And one about to be returned to the system is not listed any more.
const LIVE_ARENA_GONE: SourcePatch = SourcePatch {
    file: "lj_alloc.c",
    what: "the memory of a closed Lua state is no longer listed",
    anchor: "void lj_alloc_destroy(void *msp)
{
  mstate ms = (mstate)msp;
  msegmentptr sp = &ms->seg;
",
    replacement: "void lj_alloc_destroy(void *msp)
{
  mstate ms = (mstate)msp;
  msegmentptr sp = &ms->seg;
  live_arena_remove(ms);  /* Civ 5 VP Installer: see patches.rs. */
",
    marker: "live_arena_remove(ms);  /* Civ 5 VP Installer: see patches.rs. */",
};

/// Where [`LIVE_ARENAS`] is asked. In an arena in use, `L` must still be a state of that arena: a
/// coroutine the collector freed is not.
const UNREF_AFTER_CLOSE: SourcePatch = SourcePatch {
    file: "lib_aux.c",
    what: "releasing a function of a closed Lua state does nothing",
    anchor: "LUALIB_API void luaL_unref(lua_State *L, int t, int ref)
{
  if (ref >= 0) {
",
    replacement: "LJ_FUNC int lj_alloc_is_live(const void *p, void **arena);

LUALIB_API void luaL_unref(lua_State *L, int t, int ref)
{
  /* Civ 5 VP Installer: the game releases functions of a state it has closed. See patches.rs. */
  void *arena;
  if (!lj_alloc_is_live(L, &arena) ||
      (arena && (L->gct != ~LJ_TTHREAD || !mref(L->glref, void) ||
		 !lj_alloc_is_live(G(L), &arena) || (arena && G(L)->allocd != arena))))
    return;
  if (ref >= 0) {
",
    marker: "Civ 5 VP Installer: the game releases functions of a state it has closed.",
};

/// Every LuaJIT C source takes the maths functions compiled into the engine, not the C
/// runtime's: `lj_def.h`, which every one includes, includes the header that renames them.
/// Why, and the rest of the change, in [`crate::luajit::detmath`].
const DETMATH_INCLUDE: SourcePatch = SourcePatch {
    file: "lj_def.h",
    what: "the C sources call the maths functions compiled into the engine",
    anchor: "#include \"lua.h\"\n\n#if defined(_MSC_VER) && (_MSC_VER < 1700)\n",
    replacement: "#include \"lua.h\"\n\
/* Civ 5 VP Installer: sin, cos, exp... are musl's, compiled in, the same bits on every\n\
** machine. See crates/toolchain/src/luajit/detmath.rs. */\n\
#include \"lj_detmath.h\"\n\n#if defined(_MSC_VER) && (_MSC_VER < 1700)\n",
    marker: "Civ 5 VP Installer: sin, cos, exp... are musl's, compiled in",
};

/// The interpreter's `math.log` and `math.sin`-like fast functions call the maths functions
/// compiled into the engine: DynASM pastes `lj_det_` to the C runtime's name, as it pastes
/// `math_` to the fast function's.
const DETMATH_VM_CALLS: SourcePatch = SourcePatch {
    file: "vm_x86.dasc",
    what: "the interpreter's maths functions are the ones compiled into the engine",
    anchor: "  |  call extern log
  |  mov BASE, RB
  |  jmp ->fff_resfp
  |
  |.macro math_extern, func
  |  .ffunc_nsse math_ .. func
  |.if not X64
  |  movsd FPARG1, xmm0
  |.endif
  |  mov RB, BASE
  |  call extern func
  |  mov BASE, RB
  |  jmp ->fff_resfp
  |.endmacro
  |
  |.macro math_extern2, func
  |  .ffunc_nnsse math_ .. func
  |.if not X64
  |  movsd FPARG1, xmm0
  |  movsd FPARG3, xmm1
  |.endif
  |  mov RB, BASE
  |  call extern func
",
    replacement: "  /* Civ 5 VP Installer: the maths functions compiled into the engine,
  ** the same bits on every machine. See crates/toolchain/src/luajit/detmath.rs. */
  |  call extern lj_det_log
  |  mov BASE, RB
  |  jmp ->fff_resfp
  |
  |.macro math_extern, func
  |  .ffunc_nsse math_ .. func
  |.if not X64
  |  movsd FPARG1, xmm0
  |.endif
  |  mov RB, BASE
  |  call extern lj_det_ .. func
  |  mov BASE, RB
  |  jmp ->fff_resfp
  |.endmacro
  |
  |.macro math_extern2, func
  |  .ffunc_nnsse math_ .. func
  |.if not X64
  |  movsd FPARG1, xmm0
  |  movsd FPARG3, xmm1
  |.endif
  |  mov RB, BASE
  |  call extern lj_det_ .. func
",
    marker: "Civ 5 VP Installer: the maths functions compiled into the engine,\n",
};

/// The interpreter's `^` calls the `pow` compiled into the engine.
const DETMATH_VM_POW: SourcePatch = SourcePatch {
    file: "vm_x86.dasc",
    what: "the interpreter's ^ is the pow compiled into the engine",
    anchor: "    |  call extern pow\n",
    replacement: "    /* Civ 5 VP Installer: the pow compiled into the engine. See detmath.rs. */
    |  call extern lj_det_pow\n",
    marker: "Civ 5 VP Installer: the pow compiled into the engine",
};

/// `math.mod`, as Lua 5.1 has it: another name for `math.fmod`.
///
/// The game's Lua 5.1 is built with the compatibility of Lua 5.0 (`LUA_COMPAT_MOD`,
/// `LUA_COMPAT_GFIND`), LuaJIT without it, and these three were all the difference between the
/// two libraries (2026-12-12). No mod installed here calls them, but a mod written against the
/// original engine that does would fail under LuaJIT only - so LuaJIT gets them back.
const COMPAT_MATH_MOD: SourcePatch = SourcePatch {
    file: "lib_math.c",
    what: "math.mod is math.fmod, as in Lua 5.1",
    anchor: "  LJ_LIB_REG(L, LUA_MATHLIBNAME, math);\n  return 1;\n",
    replacement: "  LJ_LIB_REG(L, LUA_MATHLIBNAME, math);
  /* Civ 5 VP Installer: math.mod, as Lua 5.1 has it. See patches.rs. */
  lua_getfield(L, -1, \"fmod\");
  lua_setfield(L, -2, \"mod\");
  return 1;\n",
    marker: "Civ 5 VP Installer: math.mod, as Lua 5.1 has it",
};

/// `string.gfind`, as Lua 5.1 has it: another name for `string.gmatch` (see
/// [`COMPAT_MATH_MOD`]). Strings reach it as a method too, through the string library.
const COMPAT_STRING_GFIND: SourcePatch = SourcePatch {
    file: "lib_string.c",
    what: "string.gfind is string.gmatch, as in Lua 5.1",
    anchor: "  LJ_LIB_REG(L, LUA_STRLIBNAME, string);\n",
    replacement: "  LJ_LIB_REG(L, LUA_STRLIBNAME, string);
  /* Civ 5 VP Installer: string.gfind, as Lua 5.1 has it. See patches.rs. */
  lua_getfield(L, -1, \"gmatch\");
  lua_setfield(L, -2, \"gfind\");\n",
    marker: "Civ 5 VP Installer: string.gfind, as Lua 5.1 has it",
};

/// `table.setn`, as Lua 5.1 has it: it checks for a table and then fails with "'setn' is
/// obsolete" (see [`COMPAT_MATH_MOD`]) - a mod that calls it gets the error it got before, not
/// one about calling nil.
const COMPAT_TABLE_SETN: SourcePatch = SourcePatch {
    file: "lib_table.c",
    what: "table.setn fails as in Lua 5.1",
    anchor: "LUALIB_API int luaopen_table(lua_State *L)
{
  LJ_LIB_REG(L, LUA_TABLIBNAME, table);\n",
    replacement: "/* Civ 5 VP Installer: table.setn, as Lua 5.1 has it. See patches.rs. */
static int vp_table_setn(lua_State *L)
{
  luaL_checktype(L, 1, LUA_TTABLE);
  luaL_error(L, LUA_QL(\"setn\") \" is obsolete\");
  return 0;
}

LUALIB_API int luaopen_table(lua_State *L)
{
  LJ_LIB_REG(L, LUA_TABLIBNAME, table);
  lua_pushcfunction(L, vp_table_setn);
  lua_setfield(L, -2, \"setn\");\n",
    marker: "Civ 5 VP Installer: table.setn, as Lua 5.1 has it",
};

/// Errors name the file as the game gave it, as the game's Lua 5.1 writes them.
///
/// Firaxis changed their Lua 5.1 so that an error, `error(msg, level)`, a syntax error and a
/// traceback line print the chunk name exactly as given, `Assets\UI\InGame\CityView.lua:2963:`,
/// where LuaJIT, like plain Lua, wraps it as `[string "..."]` and cuts it after about 45
/// characters: under LuaJIT the paths of mod files, `Assets\DLC\VP_MODPACK\Mods\(2) Vox
/// Populi\...`, lost their file names in `Lua.log` (asked for by a Vox Populi developer,
/// 2026-12-13). `debug.getinfo` gives the short form in both engines ([`PUC_SHORT_SRC`]). This
/// patch is the one place every runtime error and `error(msg, level)` get their position from.
const CHUNKNAME_IN_ERRORS: SourcePatch = SourcePatch {
    file: "lj_debug.c",
    what: "errors name the file as the game gave it",
    anchor: "\tchar buf[LUA_IDSIZE];
\tlj_debug_shortname(buf, proto_chunkname(pt), pt->firstline);
\tlj_strfmt_pushf(L, \"%s:%d: %s\", buf, line, msg);\n",
    replacement: "\t/* Civ 5 VP Installer: the chunk name as given. See patches.rs. */
\tlj_strfmt_pushf(L, \"%s:%d: %s\", strdata(proto_chunkname(pt)), line, msg);\n",
    marker: "Civ 5 VP Installer: the chunk name as given.",
};

/// Syntax errors name the file as the game gave it (see [`CHUNKNAME_IN_ERRORS`]).
const CHUNKNAME_IN_SYNTAX_ERRORS: SourcePatch = SourcePatch {
    file: "lj_err.c",
    what: "syntax errors name the file as the game gave it",
    anchor: "  char buff[LUA_IDSIZE];
  const char *msg;
  lj_debug_shortname(buff, src, line);
  msg = lj_strfmt_pushvf(L, err2msg(em), argp);
  msg = lj_strfmt_pushf(L, \"%s:%d: %s\", buff, line, msg);\n",
    replacement: "  const char *msg;
  /* Civ 5 VP Installer: syntax errors with the chunk name as given. See patches.rs. */
  msg = lj_strfmt_pushvf(L, err2msg(em), argp);
  msg = lj_strfmt_pushf(L, \"%s:%d: %s\", strdata(src), line, msg);\n",
    marker: "Civ 5 VP Installer: syntax errors with the chunk name as given.",
};

/// Traceback lines name the file as the game gave it (see [`CHUNKNAME_IN_ERRORS`]), the
/// line of a C function included: `=[C]: in function 'pcall'`, as the original engine has it.
const CHUNKNAME_IN_TRACEBACKS: SourcePatch = SourcePatch {
    file: "lj_debug.c",
    what: "tracebacks name the file as the game gave it",
    anchor: "      lua_pushfstring(L, \"\\n\\t%s:\", ar.short_src);\n",
    replacement: "      /* Civ 5 VP Installer: tracebacks with the chunk name as given. */
      lua_pushfstring(L, \"\\n\\t%s:\", ar.source);\n",
    marker: "Civ 5 VP Installer: tracebacks with the chunk name as given.",
};

/// A function in a traceback is named by its file as the game gave it, too.
const CHUNKNAME_IN_TRACEBACK_FUNCTIONS: SourcePatch = SourcePatch {
    file: "lj_debug.c",
    what: "functions in tracebacks name the file as the game gave it",
    anchor: "\t\t\tar.short_src, ar.linedefined);\n",
    replacement: "\t\t\tar.source, ar.linedefined);  /* Civ 5 VP Installer: as given. */\n",
    marker: "ar.source, ar.linedefined);  /* Civ 5 VP Installer: as given. */",
};

/// `debug.getinfo` shortens a chunk name by the rule of Lua 5.1 (`luaO_chunkid`): a file
/// name kept to its last 52 characters, a string to its first 43 and its first line - LuaJIT
/// keeps 56 and 45 and stops at any control character, a tab too. The game's Lua 5.1 shortens
/// as plain 5.1 does (see [`CHUNKNAME_IN_ERRORS`]). The `[builtin:` form, for code compiled
/// into LuaJIT, stays.
const PUC_SHORT_SRC: SourcePatch = SourcePatch {
    file: "lj_debug.c",
    what: "debug.getinfo shortens a chunk name as Lua 5.1 does",
    anchor: "  } else if (*src == '@') {  /* Output \"source\", or \"...source\". */
    size_t len = str->len-1;
    src++;  /* Skip the `@' */
    if (len >= LUA_IDSIZE) {
      src += len-(LUA_IDSIZE-4);  /* Get last part of file name. */
      *out++ = '.'; *out++ = '.'; *out++ = '.';
    }
    strcpy(out, src);
  } else {  /* Output [string \"string\"] or [builtin:name]. */
    size_t len;  /* Length, up to first control char. */
    for (len = 0; len < LUA_IDSIZE-12; len++)
      if (((const unsigned char *)src)[len] < ' ') break;
    strcpy(out, line == ~(BCLine)0 ? \"[builtin:\" : \"[string \\\"\"); out += 9;
    if (src[len] != '\\0') {  /* Must truncate? */
      if (len > LUA_IDSIZE-15) len = LUA_IDSIZE-15;
      strncpy(out, src, len); out += len;
      strcpy(out, \"...\"); out += 3;
    } else {
      strcpy(out, src); out += len;
    }
    strcpy(out, line == ~(BCLine)0 ? \"]\" : \"\\\"]\");
  }\n",
    replacement: "  } else if (*src == '@') {
    /* Civ 5 VP Installer: shortened as Lua 5.1 shortens it. See patches.rs. */
    size_t len = str->len-1, keep = LUA_IDSIZE - sizeof(\" '...' \");
    src++;
    if (len > keep) {
      src += len-keep;
      *out++ = '.'; *out++ = '.'; *out++ = '.';
    }
    strcpy(out, src);
  } else if (line != ~(BCLine)0) {
    size_t len = strcspn(src, \"\\n\\r\"), keep = LUA_IDSIZE - sizeof(\" [string \\\"...\\\"] \");
    if (len > keep) len = keep;
    strcpy(out, \"[string \\\"\"); out += 9;
    if (src[len] != '\\0') {
      strncpy(out, src, len); out += len;
      strcpy(out, \"...\"); out += 3;
    } else {
      strcpy(out, src); out += len;
    }
    strcpy(out, \"\\\"]\");
  } else {  /* Output [builtin:name]. */
    size_t len;  /* Length, up to first control char. */
    for (len = 0; len < LUA_IDSIZE-12; len++)
      if (((const unsigned char *)src)[len] < ' ') break;
    strcpy(out, \"[builtin:\"); out += 9;
    if (src[len] != '\\0') {  /* Must truncate? */
      if (len > LUA_IDSIZE-15) len = LUA_IDSIZE-15;
      strncpy(out, src, len); out += len;
      strcpy(out, \"...\"); out += 3;
    } else {
      strcpy(out, src); out += len;
    }
    strcpy(out, \"]\");
  }\n",
    marker: "Civ 5 VP Installer: shortened as Lua 5.1 shortens it.",
};

/// A full collection the program asks for first throws the compiled code away.
///
/// Compiled code keeps the functions it inlined alive, and with them everything those functions
/// see. When the game takes an interface screen down it asks for a full collection, and only a
/// finalizer that runs in it unsubscribes the screen from the game's events. Compiled code of a
/// screen that stays kept such a screen, emptied but still subscribed, so after loading a second
/// game its functions ran on and failed on missing names (found 2027-01-01). Lua 5.1 has no
/// compiled code, so there the screen goes at once. What is still needed is compiled again.
const COLLECT_FLUSHES_TRACES: SourcePatch = SourcePatch {
    what: "a full collection that compiled code cannot hold up",
    file: "lj_api.c",
    anchor: "  case LUA_GCCOLLECT:\n    lj_gc_fullgc(L);\n",
    replacement: "  case LUA_GCCOLLECT:
#if LJ_HASJIT
    /* Civ 5 VP Installer: traces keep the functions they inlined alive. */
    if (!tvref(g->jit_base))
      lj_trace_flushall(L);
#endif
    lj_gc_fullgc(L);\n",
    marker: "Civ 5 VP Installer: traces keep the functions they inlined alive.",
};

/// Every patch, in the order they are applied.
const PATCHES: [SourcePatch; 20] = [
    PREFIX_RELATIVE_INSERT,
    PUC_STRING_SLOTS,
    PUC_REHASH_ORDER,
    INTERNAL_ALLOCATOR,
    LIVE_ARENAS,
    LIVE_ARENA_MADE,
    LIVE_ARENA_GONE,
    UNREF_AFTER_CLOSE,
    COLLECT_FLUSHES_TRACES,
    DETMATH_INCLUDE,
    DETMATH_VM_CALLS,
    DETMATH_VM_POW,
    COMPAT_MATH_MOD,
    COMPAT_STRING_GFIND,
    COMPAT_TABLE_SETN,
    CHUNKNAME_IN_ERRORS,
    CHUNKNAME_IN_SYNTAX_ERRORS,
    CHUNKNAME_IN_TRACEBACKS,
    CHUNKNAME_IN_TRACEBACK_FUNCTIONS,
    PUC_SHORT_SRC,
];

/// What one run of [`apply`] did, for the log.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct PatchReport {
    /// Patches this run wrote.
    pub applied: Vec<&'static str>,
    /// Patches that were already in the source from an earlier build.
    pub already_there: Vec<&'static str>,
}

/// Make the checkout's `src` say what the engine needs it to say.
///
/// Idempotent: the LuaJIT checkout is fetched once and reused, so most builds find their own
/// earlier edits and leave them alone.
pub fn apply(src: &Path) -> Result<PatchReport, ToolchainError> {
    let mut report = PatchReport::default();
    for patch in &PATCHES {
        let path = src.join(patch.file);
        let text = std::fs::read_to_string(&path).map_err(|error| {
            ToolchainError::new(
                "The downloaded LuaJIT source is incomplete.",
                format!("could not read {}: {error}", path.display()),
            )
        })?;

        if text.contains(patch.marker) {
            report.already_there.push(patch.what);
            continue;
        }

        let occurrences = text.matches(patch.anchor).count();
        if occurrences != 1 {
            // Loud, and on purpose. This fires when the pinned commit moves, and the failure
            // a maintainer wants then is "your patch no longer applies", not a quiet build
            // that ships the bug the patch exists to fix.
            return Err(ToolchainError::new(
                "The downloaded LuaJIT source is not the expected version, so the engine was not \
                 built.",
                format!(
                    "the text {} patches in {} was found {occurrences} times, expected once",
                    patch.what, patch.file
                ),
            ));
        }

        // Written beside and renamed over: a file cut off mid-write holds neither the anchor
        // nor the marker, and every build after refused the source as the wrong version
        // (found 2026-12-05).
        let patched = text.replacen(patch.anchor, patch.replacement, 1);
        let mut partial = path.as_os_str().to_owned();
        partial.push(".partial");
        let partial = std::path::PathBuf::from(partial);
        std::fs::write(&partial, patched)
            .and_then(|()| std::fs::rename(&partial, &path))
            .map_err(|error| {
                let _ = std::fs::remove_file(&partial);
                crate::error::io_error("patch the LuaJIT source", &path, &error)
            })?;
        report.applied.push(patch.what);
    }
    Ok(report)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    /// A stand-in checkout: every file a patch edits, holding the real anchors between lines
    /// the patches must leave alone.
    fn checkout_with_stock_source() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for patch in &PATCHES {
            let path = dir.path().join(patch.file);
            let mut text = std::fs::read_to_string(&path).unwrap_or_default();
            text.push_str(&format!("before\n{}\nafter\n", patch.anchor));
            std::fs::write(path, text).unwrap();
        }
        dir
    }

    fn read(dir: &tempfile::TempDir, patch: &SourcePatch) -> String {
        std::fs::read_to_string(dir.path().join(patch.file)).unwrap()
    }

    #[test]
    fn a_stock_checkout_is_patched() {
        let dir = checkout_with_stock_source();

        let report = apply(dir.path()).unwrap();

        assert_eq!(report.applied.len(), PATCHES.len());
        assert!(report.already_there.is_empty());
        for patch in &PATCHES {
            let text = read(&dir, patch);
            assert!(
                text.contains(patch.replacement),
                "{} was not applied",
                patch.what
            );
            assert!(text.starts_with("before\n") && text.ends_with("after\n"));
        }
        assert!(read(&dir, &PREFIX_RELATIVE_INSERT).contains("lj_tab_getint(t, i)"));
    }

    /// The checkout is fetched once and reused, so every build after the first finds its own
    /// edits. Re-applying them would be a build that fails on its second run.
    #[test]
    fn a_checkout_already_patched_is_left_alone() {
        let dir = checkout_with_stock_source();
        apply(dir.path()).unwrap();
        let once: Vec<String> = PATCHES.iter().map(|patch| read(&dir, patch)).collect();

        let report = apply(dir.path()).unwrap();

        assert_eq!(report.already_there.len(), PATCHES.len());
        assert!(report.applied.is_empty());
        let twice: Vec<String> = PATCHES.iter().map(|patch| read(&dir, patch)).collect();
        assert_eq!(once, twice, "a second run must change nothing");
    }

    /// The failure that matters: someone moves the pinned commit and an anchor is gone. A
    /// build that silently skipped the patch would ship the bug it exists to fix - and for
    /// every patch, not only the first one applied.
    #[test]
    fn a_source_the_patch_does_not_fit_is_refused() {
        for patch in &PATCHES {
            let dir = checkout_with_stock_source();
            std::fs::write(
                dir.path().join(patch.file),
                format!("a {} from some other version\n", patch.file),
            )
            .unwrap();

            let error = apply(dir.path()).unwrap_err();

            assert!(
                error.detail().contains("expected once") && error.detail().contains(patch.file),
                "{}",
                error.detail()
            );
            assert!(
                error.message().contains("is not the expected version"),
                "{}",
                error.message()
            );
        }
    }

    /// The marker is how a build recognises its own earlier edit. One that the stock source
    /// already contained would make every checkout look patched, and the fix would never go
    /// in - silently, which is the one way a patch must not fail.
    #[test]
    fn a_marker_is_only_ever_found_in_its_own_replacement() {
        for patch in &PATCHES {
            assert!(patch.replacement.contains(patch.marker), "{}", patch.what);
            assert!(!patch.anchor.contains(patch.marker), "{}", patch.what);
        }
    }
}
