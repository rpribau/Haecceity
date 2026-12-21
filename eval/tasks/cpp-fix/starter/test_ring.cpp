#include <cstdio>
#include "ring_buffer.hpp"

static int failures = 0;
#define CHECK(cond) do { if (!(cond)) { std::printf("FAIL: %s (line %d)\n", #cond, __LINE__); ++failures; } } while (0)

int main() {
    RingBuffer<int, 3> rb;
    CHECK(rb.push(1));
    CHECK(rb.push(2));
    CHECK(rb.push(3));
    CHECK(rb.full());
    CHECK(!rb.push(4));
    int v = 0;
    CHECK(rb.pop(v) && v == 1);
    CHECK(rb.pop(v) && v == 2);
    CHECK(rb.push(4));
    CHECK(rb.push(5));
    CHECK(rb.size() == 3);
    CHECK(rb.pop(v) && v == 3);
    CHECK(rb.pop(v) && v == 4);
    CHECK(rb.pop(v) && v == 5);
    CHECK(!rb.pop(v));
    for (int round = 0; round < 10; ++round) {
        CHECK(rb.push(round));
        CHECK(rb.pop(v) && v == round);
    }
    if (failures == 0) std::printf("all tests passed\n");
    return failures != 0;
}
