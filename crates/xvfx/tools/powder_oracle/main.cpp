// Powder / Disc oracle for crates/xvfx: random synthetic Smpl blocks run through the Godot sim's C++ twin
// (Waju-Sims native/xiv_vfx_native/src/create.cpp `powder_create`, core.cpp `powder_sim_range` / `powder_build_range` /
// `disc_pos_range` / `disc_shape`; bit-identical to the GDScript per tests/xvfx_native_test.gd sections 9-15).
// Not part of the Rust build: build.ps1 compiles the sources from their place in Waju-Sims (nothing copied) with a stub
// for godot-cpp's UtilityFunctions (C runtime sin / cos / acos). No game data: every input is generated from a fixed seed.
//
// Output (tests/data/powder_oracle.txt), one token stream per case; doubles as 16 hex digits, floats as 8 hex digits:
//   P <case>  prm 37d  rng 4u  pm <active> <nidx> idx.. <nv> v(6f each)..  bm <same>  out 4u  fi n*13 int  fd n*13 d
//             sim 15d  build 57d  w 12f  frames F, then per frame: st n int  age n d  na <alive> pos uv col idx
//   D <case>  prm 22d  m 12f  nv ni  pos nv*3 f  col nv*4 f  uvt nv*2 f  idx ni int
#include "core.hpp"
#include "curve.hpp"

#include <cinttypes>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <vector>

using namespace xvn;

namespace {

uint64_t g_state = 0x2545f4914f6cdd1dULL;
uint64_t splitmix() {
	uint64_t z = (g_state += 0x9e3779b97f4a7c15ULL);
	z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9ULL;
	z = (z ^ (z >> 27)) * 0x94d049bb133111ebULL;
	return z ^ (z >> 31);
}
int64_t irand(int64_t lo, int64_t hi) {
	return lo + static_cast<int64_t>(splitmix() % static_cast<uint64_t>(hi - lo + 1));
}
double frand(double lo, double hi) {
	return lo + (hi - lo) * (static_cast<double>(splitmix() >> 11) / 9007199254740992.0);
}
double f32v(double lo, double hi) {
	return static_cast<double>(static_cast<float>(frand(lo, hi)));
}

FILE *out = nullptr;
void pd(double d) {
	uint64_t u;
	std::memcpy(&u, &d, 8);
	std::fprintf(out, " %016" PRIx64, u);
}
void pf(float f) {
	uint32_t u;
	std::memcpy(&u, &f, 4);
	std::fprintf(out, " %08" PRIx32, u);
}
void pi(int64_t v) {
	std::fprintf(out, " %" PRId64, v);
}
void tag(const char *t) {
	std::fprintf(out, " %s", t);
}

double c_sin(double x) { return std::sin(x); }
double c_cos(double x) { return std::cos(x); }
double c_pow(double x, double y) { return std::pow(x, y); }

// the particle program of ptcl_eval with no curve and no random record (draws nothing)
std::vector<double> empty_prog() {
	std::vector<double> p{1.0};
	for (int g = 0; g < 3; g++) {
		p.insert(p.end(), {g == 0 ? 1.0 : 0.0, 0.0, 0.0});
		for (int k = 0; k < 3; k++) {
			p.insert(p.end(), {0.0, 0.0, 0.0});
		}
		for (int k = 0; k < 3; k++) {
			p.insert(p.end(), {0.0, 0.0, 0.0, 0.0, 0.0, 0.0});
		}
	}
	// colour block C
	p.insert(p.end(), {0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0});
	for (int i = 0; i < 4; i++) {
		p.insert(p.end(), {0.0, 0.0, 0.0, 0.0, 0.0, 0.0});
	}
	for (int i = 0; i < 4; i++) {
		p.insert(p.end(), {0.0, 0.0, 0.0, 0.0});
	}
	p.insert(p.end(), {0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0});
	return p;
}

Xf rand_xf(double s) {
	Xf w;
	for (int i = 0; i < 3; i++) {
		for (int j = 0; j < 3; j++) {
			w.r[i][j] = static_cast<float>(frand(-s, s));
		}
		w.o[i] = static_cast<float>(frand(-5.0, 5.0));
	}
	return w;
}
void print_xf(const Xf &w) {
	tag("w");
	for (int i = 0; i < 3; i++) {
		for (int j = 0; j < 3; j++) {
			pf(w.r[i][j]);
		}
	}
	for (int i = 0; i < 3; i++) {
		pf(w.o[i]);
	}
}

struct Fill {
	std::vector<int32_t> idx;
	std::vector<float> v;
	ModelFill mf;
};
void make_fill(Fill &f, bool active, const char *name) {
	f.idx.clear();
	f.v.clear();
	if (active) {
		const int64_t nv = irand(1, 8);
		for (int64_t k = 0; k < nv * 6; k++) {
			f.v.push_back(static_cast<float>(frand(-2.0, 2.0)));
		}
		const int64_t ni = irand(1, 10);
		for (int64_t k = 0; k < ni; k++) {
			f.idx.push_back(static_cast<int32_t>(irand(0, nv - 1)));
		}
	}
	f.mf.idx = std::span<const int32_t>(f.idx);
	f.mf.v = std::span<const float>(f.v);
	f.mf.active = active;
	tag(name);
	pi(active ? 1 : 0);
	pi(static_cast<int64_t>(f.idx.size()));
	for (int32_t i : f.idx) {
		pi(i);
	}
	pi(static_cast<int64_t>(f.v.size() / 6));
	for (float x : f.v) {
		pf(x);
	}
}

void powder_case(int c, const MathFns &mf) {
	std::fprintf(out, "P %d", c);
	const int64_t n = irand(1, 24);
	const int64_t G = irand(1, 3);
	const int64_t posmode = std::vector<int64_t>{0, 0, 1, 2}[static_cast<size_t>(irand(0, 3))];
	const int64_t dirmode = irand(0, 5);
	const int64_t bind_model = std::vector<int64_t>{-1, -1, 1, 7}[static_cast<size_t>(irand(0, 3))];
	const int64_t tcols = irand(1, 4), trows = irand(1, 4);
	std::vector<double> prm = {static_cast<double>(n), static_cast<double>(G), static_cast<double>(posmode), static_cast<double>(dirmode),
		static_cast<double>(bind_model), static_cast<double>(irand(1, 3)), static_cast<double>(irand(0, 1) * 3), static_cast<double>(irand(0, 1)),
		static_cast<double>(irand(0, 1)), static_cast<double>(irand(-3, 6)), static_cast<double>(irand(0, 1) * 5), static_cast<double>(trows),
		static_cast<double>(tcols), static_cast<double>(irand(0, 6))};
	for (int k = 0; k < 3; k++) prm.push_back(f32v(0.0, 3.0));          // f00 f04 f08
	for (int k = 0; k < 4; k++) prm.push_back(f32v(0.5, 1.5));          // f38 f3c f40 f44
	for (int k = 0; k < 6; k++) prm.push_back(f32v(-3.0, 3.0));         // bases
	for (int k = 0; k < 6; k++) prm.push_back(f32v(0.0, 2.0));          // ranges
	for (int k = 0; k < 2; k++) prm.push_back(f32v(0.0, 0.5));          // f78 f7c
	for (int k = 0; k < 2; k++) prm.push_back(f32v(0.0, 1.5));          // f80 f84
	tag("prm");
	for (double d : prm) pd(d);
	Rng rng{{static_cast<uint64_t>(irand(1, 0xffffffffLL)), static_cast<uint64_t>(irand(1, 0xffffffffLL)), static_cast<uint64_t>(irand(1, 0xffffffffLL)),
		static_cast<uint64_t>(irand(1, 0xffffffffLL))}};
	tag("rng");
	for (int k = 0; k < 4; k++) pi(static_cast<int64_t>(rng.s[k]));
	Fill pm, bm;
	make_fill(pm, posmode != 2 && (posmode == 1 || dirmode == 5), "pm");
	make_fill(bm, posmode != 2 && bind_model == 1, "bm");
	std::vector<int32_t> fi;
	std::vector<double> fd;
	double pout[13];
	const std::vector<double> prog = empty_prog();
	const bool ok = powder_create(std::span<const double>(prm), std::span<const double>(prog), rng, fi, fd, pout, &pm.mf, &bm.mf);
	if (!ok) {
		std::fprintf(stderr, "powder_create failed (case %d)\n", c);
		std::exit(3);
	}
	tag("out");
	for (int k = 0; k < 4; k++) pi(static_cast<int64_t>(rng.s[k]));
	tag("fi");
	for (int32_t v : fi) pi(v);
	tag("fd");
	for (double v : fd) pd(v);
	// sim: the same Smpl as the creation (SIPT = posmode, VBMN = bind_model)
	const int64_t bbnp = irand(0, 1);
	const double ca = irand(0, 1) ? 1.0 : f32v(0.9, 1.0);
	const int64_t cril = irand(0, 30);
	const int64_t bcrn = irand(0, 1);
	const int64_t uvlc = std::vector<int64_t>{0, 0, 2, -1}[static_cast<size_t>(irand(0, 3))];
	const int64_t uiv = irand(0, 4);
	const double ird0 = f32v(-1.0, 0.5), ird1 = f32v(0.0, 0.2);
	const double dt = irand(0, 2) ? 1.0 : 0.5;
	std::vector<double> sim = {dt, 2.0, (bbnp != 0 || posmode == 2) ? 1.0 : 0.0, (posmode == 2 || bind_model == -1) ? 1.0 : 0.0, ca, ca, f32v(0.9, 1.0),
		static_cast<double>((trows * tcols) & 0xffff), bind_model == -1 ? 1.0 : 0.0, ird0, ird1, static_cast<double>(cril), static_cast<double>(bcrn),
		static_cast<double>(uvlc), static_cast<double>(uiv)};
	tag("sim");
	for (double d : sim) pd(d);
	std::vector<double> build = {f32v(-0.05, 0.05), f32v(-0.05, 0.05), f32v(-0.05, 0.05), static_cast<double>(irand(0, 1)), static_cast<double>(tcols),
		static_cast<double>(trows), static_cast<double>(posmode), static_cast<double>(bind_model), ird0, ird1, static_cast<double>(bbnp),
		static_cast<double>(uiv), static_cast<double>(uvlc), static_cast<double>(cril), f32v(0.5, 2.0)};
	for (int k = 0; k < 6; k++) build.push_back(f32v(-0.5, 2.0));   // sb se pvt
	int64_t tk = irand(0, 3);
	for (int k = 0; k < 4; k++) {
		build.push_back(static_cast<double>(tk));
		tk += irand(1, 10);
	}
	for (int k = 0; k < 16; k++) build.push_back(static_cast<double>(irand(0, 255)));
	for (int k = 0; k < 9; k++) build.push_back(f32v(-1.0, 1.0));   // B rows
	for (int k = 0; k < 3; k++) build.push_back(f32v(0.5, 2.0));    // eff
	for (int k = 0; k < 4; k++) build.push_back(1.0);               // inst_col
	tag("build");
	for (double d : build) pd(d);
	const Xf w = rand_xf(2.0);
	print_xf(w);
	SimParams sp;
	BuildParams bp;
	sp.parse(std::span<const double>(sim));
	bp.parse(std::span<const double>(build));
	const int F = 8;
	tag("frames");
	pi(F);
	std::vector<float> fv(static_cast<size_t>(n) * FV, 0.0f);
	for (int f = 0; f < F; f++) {
		PowderSoA s{std::span<int32_t>(fi), std::span<double>(fd), std::span<float>(fv)};
		powder_sim_range(s, sp, w, 0, static_cast<size_t>(n));
		tag("st");
		for (int64_t k = 0; k < n; k++) pi(fi[static_cast<size_t>(k * FI)]);
		tag("age");
		for (int64_t k = 0; k < n; k++) pd(fd[static_cast<size_t>(k * FD)]);
		PowderSoAConst sc{std::span<const int32_t>(fi), std::span<const double>(fd), std::span<const float>(fv)};
		std::vector<uint32_t> slot(static_cast<size_t>(n));
		const size_t alive = powder_alive_prefix(sc, std::span<uint32_t>(slot));
		std::vector<float> pos(alive * 12), uv(alive * 8), col(alive * 16);
		std::vector<int32_t> idx(alive * 6);
		powder_build_range(sc, bp, w, mf, std::span<const uint32_t>(slot), 0, static_cast<size_t>(n), pos.data(), uv.data(), col.data(), idx.data());
		tag("na");
		pi(static_cast<int64_t>(alive));
		for (float x : pos) pf(x);
		for (float x : uv) pf(x);
		for (float x : col) pf(x);
		for (int32_t x : idx) pi(x);
	}
	std::fprintf(out, "\n");
}

void disc_case(int c, const MathFns &mf) {
	std::fprintf(out, "D %d", c);
	std::vector<double> prm;
	for (int k = 0; k < 2; k++) prm.push_back(frand(0.0, 3.0));
	for (int k = 0; k < 2; k++) prm.push_back(frand(0.0, 1.0));
	for (int k = 0; k < 4; k++) prm.push_back(frand(-1.0, 1.0));
	prm.push_back(frand(0.0, 6.3));
	prm.push_back(f32v(-1.0, 1.0));
	prm.push_back(std::vector<double>{1.0, 0.5, 0.0}[static_cast<size_t>(irand(0, 2))]);
	prm.push_back(static_cast<double>(irand(0, 6)));
	prm.push_back(static_cast<double>(irand(0, 6)));
	prm.push_back(static_cast<double>(irand(0, 3)));
	for (int k = 0; k < 8; k++) prm.push_back(f32v(0.0, 1.0));
	tag("prm");
	for (double d : prm) pd(d);
	const Xf m = rand_xf(3.0);
	print_xf(m);
	DiscParams D;
	D.parse(std::span<const double>(prm));
	const int64_t nv = D.vertex_count(), ni = D.index_count();
	std::vector<float> pos(static_cast<size_t>(nv) * 3), col(static_cast<size_t>(nv) * 4), uvt(static_cast<size_t>(nv) * 2);
	std::vector<int32_t> idx(static_cast<size_t>(ni));
	if (nv > 0) {
		disc_pos_range(D, m, mf, 0, D.parts * D.rows, pos.data());
		disc_shape(D, col.data(), uvt.data(), idx.data());
	}
	tag("nv");
	pi(nv);
	pi(ni);
	for (float x : pos) pf(x);
	for (float x : col) pf(x);
	for (float x : uvt) pf(x);
	for (int32_t x : idx) pi(x);
	std::fprintf(out, "\n");
}

} // namespace

int main(int argc, char **argv) {
	if (argc < 2) {
		std::fprintf(stderr, "usage: powder_oracle <out.txt>\n");
		return 2;
	}
	out = std::fopen(argv[1], "w");
	if (!out) {
		return 2;
	}
	MathFns mf;
	mf.sin = c_sin;
	mf.cos = c_cos;
	mf.pow = c_pow;
	roll_tables_init(mf);
	for (int c = 0; c < 60; c++) {
		powder_case(c, mf);
	}
	for (int c = 0; c < 120; c++) {
		disc_case(c, mf);
	}
	std::fclose(out);
	return 0;
}
