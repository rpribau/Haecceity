#include <cstdio>
#include "matrix.hpp"

static int failures = 0;
#define CHECK(cond) do { if (!(cond)) { std::printf("FAIL: %s (line %d)\n", #cond, __LINE__); ++failures; } } while (0)

int main() {
    Matrix m(2, 3);
    double v = 1;
    for (std::size_t r = 0; r < 2; ++r)
        for (std::size_t c = 0; c < 3; ++c) m.at(r, c) = v++;
    const Matrix& cm = m;
    Matrix t = cm.transpose();
    CHECK(t.rows() == 3 && t.cols() == 2);
    CHECK(t.at(0, 0) == 1 && t.at(0, 1) == 4);
    CHECK(t.at(1, 0) == 2 && t.at(2, 1) == 6);
    CHECK(t.transpose() == m);
    Matrix e(0, 4);
    CHECK(e.transpose().rows() == 4 && e.transpose().cols() == 0);
    if (failures == 0) std::printf("all tests passed\n");
    return failures != 0;
}
