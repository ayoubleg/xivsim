// Stand-in for godot-cpp's UtilityFunctions so that Waju-Sims native/xiv_vfx_native/src/create.cpp compiles outside
// Godot: sin / cos / acos of the C runtime (the oracle and the Rust runtime then use the same libm; the real extension
// calls back into the MinGW-built engine, a few ULP away).
#pragma once
#include <cmath>
namespace godot {
struct UtilityFunctions {
	static double sin(double x) { return std::sin(x); }
	static double cos(double x) { return std::cos(x); }
	static double acos(double x) { return std::acos(x); }
};
} // namespace godot
