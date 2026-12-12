/*
** Civ 5 VP Installer: the maths functions every LuaJIT file calls are musl's, compiled into
** the engine, rather than the C runtime's. See crates/toolchain/src/luajit/detmath.rs.
**
** The C runtime's sin, cos, exp... answer differently in the last bit on Windows and under
** Wine (and the Universal CRT picks its code by the processor), so the same Lua gave two
** players two answers. musl's are plain C over doubles: the same bits on every machine.
**
** <math.h> comes first, so its declarations keep the C runtime's names; every use after this
** header, the definitions in the lj_dm_*.c files included, takes the lj_det_ ones.
*/
#ifndef _LJ_DETMATH_H
#define _LJ_DETMATH_H

#include <math.h>

double lj_det_sin(double);
double lj_det_cos(double);
double lj_det_tan(double);
double lj_det_asin(double);
double lj_det_acos(double);
double lj_det_atan(double);
double lj_det_atan2(double, double);
double lj_det_sinh(double);
double lj_det_cosh(double);
double lj_det_tanh(double);
double lj_det_exp(double);
double lj_det_expm1(double);
double lj_det_log(double);
double lj_det_log10(double);
double lj_det_log2(double);
double lj_det_pow(double, double);
double lj_det_fmod(double, double);
double lj_det_scalbn(double, int);

#define sin lj_det_sin
#define cos lj_det_cos
#define tan lj_det_tan
#define asin lj_det_asin
#define acos lj_det_acos
#define atan lj_det_atan
#define atan2 lj_det_atan2
#define sinh lj_det_sinh
#define cosh lj_det_cosh
#define tanh lj_det_tanh
#define exp lj_det_exp
#define expm1 lj_det_expm1
#define log lj_det_log
#define log10 lj_det_log10
#define log2 lj_det_log2
#define pow lj_det_pow
#define fmod lj_det_fmod
#define scalbn lj_det_scalbn

#endif
