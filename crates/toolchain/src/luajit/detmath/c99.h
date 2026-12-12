/* The C99 names musl's maths sources use that the build's <math.h> - Visual C++ 2008's,
** older than C99 - does not have. Each lj_dm_*.c includes this before the musl file it wraps.
** See crates/toolchain/src/luajit/detmath.rs.
**
** With SSE2, doubles are evaluated as doubles, so double_t is double.
*/
#ifndef _LJ_DETMATH_C99_H
#define _LJ_DETMATH_C99_H

#include <math.h>

typedef double double_t;
typedef float float_t;
#ifndef INFINITY
#define INFINITY __builtin_inff()
#endif
#ifndef NAN
#define NAN __builtin_nanf("")
#endif
#ifndef isnan
#define isnan(x) __builtin_isnan(x)
#endif

#endif
