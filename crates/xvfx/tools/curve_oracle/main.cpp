// Curve / RNG oracle for crates/xvfx: random synthetic curve programs evaluated by the Godot sim's C++ twin
// (Waju-Sims native/xiv_vfx_native/src/curve.cpp, bit-identical to the GDScript per tests/xvfx_native_test.gd).
// Not part of the Rust build. The curve sources are compiled from their place in Waju-Sims (not copied):
//   build.ps1 in this folder; output = tests/data/curve_oracle.txt (inputs and expected outputs, doubles as hex bits).
// No game data is involved: every curve is generated here from a fixed seed.
#include "curve.hpp"

#include <cinttypes>
#include <cstdio>
#include <cstring>
#include <vector>

using namespace xvn;

namespace {

uint64_t g_state = 0x9e3779b97f4a7c15ULL;
uint64_t splitmix() {
	uint64_t z = (g_state += 0x9e3779b97f4a7c15ULL);
	z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9ULL;
	z = (z ^ (z >> 27)) * 0x94d049bb133111ebULL;
	return z ^ (z >> 31);
}
int64_t irand(int64_t lo, int64_t hi) {   // inclusive
	return lo + static_cast<int64_t>(splitmix() % static_cast<uint64_t>(hi - lo + 1));
}
double frand(double lo, double hi) {
	return lo + (hi - lo) * (static_cast<double>(splitmix() >> 11) / 9007199254740992.0);
}
uint64_t bits(double d) {
	uint64_t u;
	std::memcpy(&u, &d, 8);
	return u;
}
// a float32 value (the AVFX stores f32), widened to double
double f32v(double lo, double hi) {
	return static_cast<double>(static_cast<float>(frand(lo, hi)));
}

FILE *out = nullptr;
std::vector<double> rec;   // the record being written to the case line too

void emit(double d) {
	rec.push_back(d);
}

void put_rec() {
	for (double d : rec) {
		std::fprintf(out, " %016" PRIx64, bits(d));
	}
}

// K record [n, pre, post, n x (T, M, A, B, V)] (curve.hpp:6). T strictly increasing unless `dup`.
void key_record(int64_t nmax) {
	const int64_t n = irand(0, nmax);
	emit(static_cast<double>(n));
	emit(static_cast<double>(irand(0, 3)));
	emit(static_cast<double>(irand(0, 3)));
	int64_t t = irand(0, 20);
	for (int64_t i = 0; i < n; i++) {
		if (n == 1) {   // xiv_vfx_native.gd prog_key: one key = [0, 0, 0, 0, V]
			emit(0); emit(0); emit(0); emit(0);
			emit(f32v(-10.0, 10.0));
			continue;
		}
		emit(static_cast<double>(t));
		emit(static_cast<double>(irand(0, 3)));
		emit(static_cast<double>(irand(-128, 127)));
		emit(static_cast<double>(irand(-128, 127)));
		emit(f32v(-10.0, 10.0));
		// ~10 % equal times (zero spans happen in real files), but never a zero total span: with first == last time the
		// repeat paths divide by int(span) = 0 (a GDScript runtime error; C++ idiv gives 0 and then reads past the record)
		t += (i == n - 2 || irand(0, 9) != 0) ? irand(1, 25) : 0;
	}
}

// RGB record [n, pre, post, n x (t, m, v2, v3, v4)]
void rgb_record() {
	const int64_t n = irand(0, 4);
	emit(static_cast<double>(n));
	emit(static_cast<double>(irand(0, 3)));
	emit(static_cast<double>(irand(0, 3)));
	int64_t t = irand(0, 10);
	for (int64_t i = 0; i < n; i++) {
		emit(static_cast<double>(t));
		emit(static_cast<double>(irand(0, 4)));
		emit(f32v(0.0, 2.0));
		emit(f32v(0.0, 2.0));
		emit(f32v(0.0, 2.0));
		t += irand(0, 9) == 0 ? 0 : irand(1, 30);
	}
}

// (present, mode, roll, K): present = the K record has keys (xiv_vfx_native.gd _prog_rand)
void rand_record() {
	const int64_t n = irand(0, 3);
	emit(n > 0 ? 1.0 : 0.0);
	emit(static_cast<double>(irand(0, 6)));
	emit(static_cast<double>(irand(-100, 100)));
	emit(static_cast<double>(n));
	emit(static_cast<double>(irand(0, 3)));
	emit(static_cast<double>(irand(0, 3)));
	int64_t t = irand(0, 20);
	for (int64_t i = 0; i < n; i++) {
		if (n == 1) {
			emit(0); emit(0); emit(0); emit(0);
			emit(f32v(-2.0, 2.0));
			continue;
		}
		emit(static_cast<double>(t));
		emit(static_cast<double>(irand(0, 3)));
		emit(static_cast<double>(irand(-128, 127)));
		emit(static_cast<double>(irand(-128, 127)));
		emit(f32v(-2.0, 2.0));
		t += irand(1, 25);
	}
}

// present flag + K (SclR.. / Bri / A blocks: `a.append(1 if p else 0); prog_key(...)`)
void flagged_key() {
	const int64_t n = irand(0, 3);
	emit(n > 0 ? 1.0 : 0.0);
	emit(static_cast<double>(n));
	emit(static_cast<double>(irand(0, 3)));
	emit(static_cast<double>(irand(0, 3)));
	int64_t t = irand(0, 20);
	for (int64_t i = 0; i < n; i++) {
		if (n == 1) {
			emit(0); emit(0); emit(0); emit(0);
			emit(f32v(0.0, 2.0));
			continue;
		}
		emit(static_cast<double>(t));
		emit(static_cast<double>(irand(0, 3)));
		emit(static_cast<double>(irand(-128, 127)));
		emit(static_cast<double>(irand(-128, 127)));
		emit(f32v(0.0, 2.0));
		t += irand(1, 25);
	}
}

Rng rand_rng() {
	Rng r;
	for (int i = 0; i < 4; i++) {
		r.s[i] = splitmix() & 0xffffffffULL;
	}
	return r;
}

void put_rng(const Rng &r) {
	std::fprintf(out, " %08" PRIx64 " %08" PRIx64 " %08" PRIx64 " %08" PRIx64, r.s[0], r.s[1], r.s[2], r.s[3]);
}

double time_value() {
	return irand(0, 3) == 0 ? static_cast<double>(irand(-40, 160)) : frand(-40.0, 160.0);
}

} // namespace

int main(int argc, char **argv) {
	if (argc < 2) {
		std::fprintf(stderr, "usage: curve_oracle <out.txt>\n");
		return 2;
	}
	out = std::fopen(argv[1], "wb");
	if (!out) {
		return 1;
	}
	std::fprintf(out, "# xvfx curve oracle: generated by crates/xvfx/tools/curve_oracle (C++ twin curve.cpp). Doubles as hex bits.\n");
	// R: rng stream, 64 steps from the seed
	{
		Rng r{{0x075bcd15, 0x159a55e5, 0x1f123bb5, 0x05491333}};
		std::fprintf(out, "R");
		for (int i = 0; i < 64; i++) {
			std::fprintf(out, " %08" PRIx64, r.next());
		}
		std::fprintf(out, "\n");
	}
	// K: key_eval(a2, a3, dflt)
	for (int c = 0; c < 1500; c++) {
		rec.clear();
		const double a2 = time_value();
		const double a3 = time_value();
		const double dflt = frand(-5.0, 5.0);
		std::fprintf(out, "K %016" PRIx64 " %016" PRIx64 " %016" PRIx64 " |", bits(a2), bits(a3), bits(dflt));
		key_record(6);
		put_rec();
		Cur cur{std::span<const double>(rec.data(), rec.size()), 0, true};
		const double v = key_eval(cur, a2, a3, dflt);
		std::fprintf(out, " => %016" PRIx64 "\n", bits(v));
	}
	// G: curve3_eval (G3 block) with a random stream state
	for (int c = 0; c < 400; c++) {
		rec.clear();
		const double a2 = time_value();
		const double a3 = time_value();
		Rng rng = rand_rng();
		std::fprintf(out, "G %016" PRIx64 " %016" PRIx64, bits(a2), bits(a3));
		put_rng(rng);
		std::fprintf(out, " |");
		emit(frand(-2.0, 2.0));                       // dflt
		emit(static_cast<double>(irand(-1, 11)));     // lay
		emit(static_cast<double>(irand(-1, 11)));     // rlay
		key_record(5);
		key_record(5);
		key_record(5);
		rand_record();
		rand_record();
		rand_record();
		put_rec();
		Cur cur{std::span<const double>(rec.data(), rec.size()), 0, true};
		double o[3];
		curve3_eval(cur, a2, a3, rng, o);
		std::fprintf(out, " => %016" PRIx64 " %016" PRIx64 " %016" PRIx64, bits(o[0]), bits(o[1]), bits(o[2]));
		put_rng(rng);
		std::fprintf(out, " %d\n", cur.ok ? 1 : 0);
	}
	// C: color_eval (C block)
	for (int c = 0; c < 300; c++) {
		rec.clear();
		const double a2 = time_value();
		const double a3 = time_value();
		Rng rng = rand_rng();
		std::fprintf(out, "C %016" PRIx64 " %016" PRIx64, bits(a2), bits(a3));
		put_rng(rng);
		std::fprintf(out, " |");
		emit(irand(0, 9) == 0 ? 0.0 : 1.0);           // is_dict
		// rgb_present + RGB record: present = n > 0
		{
			const size_t flag_at = rec.size();
			emit(0.0);
			const size_t n_at = rec.size();
			rgb_record();
			const bool p = rec[n_at] > 0.0;
			rec[flag_at] = p ? 1.0 : 0.0;
		}
		flagged_key();                                // A
		for (int i = 0; i < 4; i++) {
			rand_record();                            // RanR..RanA
		}
		for (int i = 0; i < 4; i++) {
			flagged_key();                            // SclR..SclA
		}
		flagged_key();                                // Bri
		rand_record();                                // RBri
		put_rec();
		Cur cur{std::span<const double>(rec.data(), rec.size()), 0, true};
		double o[4];
		color_eval(cur, a2, a3, rng, o);
		std::fprintf(out, " => %016" PRIx64 " %016" PRIx64 " %016" PRIx64 " %016" PRIx64, bits(o[0]), bits(o[1]), bits(o[2]), bits(o[3]));
		put_rng(rng);
		std::fprintf(out, " %d\n", cur.ok ? 1 : 0);
	}
	std::fclose(out);
	return 0;
}
