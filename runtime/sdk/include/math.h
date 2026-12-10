/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * libsystem_m subset. */
#ifndef _MACBOX_MATH_H
#define _MACBOX_MATH_H
#include <_macbox_cdefs.h>
#define M_PI 3.14159265358979323846264338327950288
#define M_E  2.71828182845904523536028747135266250
#define HUGE_VAL __builtin_huge_val()
#define INFINITY __builtin_inff()
#define NAN __builtin_nanf("")
#define isnan(x) __builtin_isnan(x)
#define isinf(x) __builtin_isinf(x)
#define isfinite(x) __builtin_isfinite(x)
__BEGIN_DECLS
double sqrt(double); double pow(double, double); double fabs(double); double floor(double);
double ceil(double); double round(double); double fmod(double, double); double exp(double);
double log(double); double log10(double); double log2(double); double sin(double); double cos(double);
double tan(double); double atan(double); double atan2(double, double); double asin(double); double acos(double);
double hypot(double, double); double trunc(double); double fmin(double, double); double fmax(double, double);
float sqrtf(float); float fabsf(float); float floorf(float); float ceilf(float); float roundf(float);
float sinf(float); float cosf(float); float powf(float, float);
__END_DECLS
#endif
