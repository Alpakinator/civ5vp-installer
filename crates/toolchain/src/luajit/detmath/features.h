/* What musl's maths sources take from musl's <features.h>: only `hidden`, the visibility of
** musl's internal helpers. A Windows DLL exports only what it marks for export, so it means
** nothing here. See crates/toolchain/src/luajit/detmath.rs.
*/
#ifndef _FEATURES_H
#define _FEATURES_H
#define hidden
#endif
