#include <iostream>
#include <string>
#include <vector>

#include "job.hpp"
#include "report.hpp"
#include "scheduler.hpp"

static int failures = 0;

#define CHECK(cond)                                                              \
    do {                                                                         \
        if (!(cond)) {                                                           \
            std::cout << "FAIL " << __FILE__ << ":" << __LINE__ << ": " #cond "\n"; \
            ++failures;                                                          \
        }                                                                        \
    } while (0)

static std::string names(const std::vector<Job>& jobs) {
    std::string s;
    for (const Job& j : jobs) {
        s += (s.empty() ? "" : ",") + j.name;
    }
    return s;
}

static void test_parse() {
    auto a = parse_job("build:30");
    CHECK(a && a->name == "build" && a->duration == 30 && a->priority == 0);
    auto b = parse_job("deploy:5:3");
    CHECK(b && b->name == "deploy" && b->duration == 5 && b->priority == 3);
    auto c = parse_job("cleanup:10:-2");
    CHECK(c && c->priority == -2);
    CHECK(!parse_job("build"));
    CHECK(!parse_job("build:0"));
    CHECK(!parse_job(":5"));
    CHECK(!parse_job("build:5:"));
    CHECK(!parse_job("build:5:high"));
    CHECK(!parse_job("build:5:1:2"));
}

static void test_format() {
    CHECK(format_job(Job{"build", 30}) == "build:30");
    CHECK(format_job(Job{"build", 30, 0}) == "build:30");
    CHECK(format_job(Job{"deploy", 5, 3}) == "deploy:5:3");
    CHECK(format_job(Job{"cleanup", 10, -2}) == "cleanup:10:-2");
    for (const char* spec : {"a:1", "b:2:7", "c:3:-1"}) {
        auto job = parse_job(spec);
        CHECK(job && format_job(*job) == spec);
    }
}

static void test_fifo_without_priorities() {
    Scheduler s;
    for (const char* n : {"a", "b", "c", "d"}) {
        s.submit(Job{n, 1});
    }
    CHECK(s.cancel("c") == 1);
    CHECK(names(s.drain()) == "a,b,d");
}

static void test_priority_order() {
    Scheduler s;
    s.submit(Job{"a", 1, 0});
    s.submit(Job{"b", 1, 2});
    s.submit(Job{"c", 1, 1});
    s.submit(Job{"d", 1, 2});
    s.submit(Job{"e", 1, 0});
    s.submit(Job{"f", 1, -1});
    s.submit(Job{"g", 1, 0});
    s.submit(Job{"h", 1, 2});
    CHECK(s.pending() == 8);
    CHECK(names(s.drain()) == "b,d,h,c,a,e,g,f");
}

static void test_priority_interleaved() {
    Scheduler s;
    for (int i = 0; i < 12; ++i) {
        s.submit(Job{"j" + std::to_string(i), 1, i % 3});
    }
    auto first = s.next();
    CHECK(first && first->name == "j2");
    s.submit(Job{"late", 1, 2});
    s.submit(Job{"urgent", 1, 5});
    CHECK(s.cancel("j8") == 1);
    CHECK(names(s.drain()) == "urgent,j5,j11,late,j1,j4,j7,j10,j0,j3,j6,j9");
}

static void test_report() {
    std::vector<Job> order{Job{"deploy", 5, 3}, Job{"build", 30}, Job{"cleanup", 10, -2}};
    CHECK(render_schedule(order) ==
          "t=0 deploy (5m) p=3\n"
          "t=5 build (30m) p=0\n"
          "t=35 cleanup (10m) p=-2\n"
          "total 45m\n");
}

int main() {
    test_parse();
    test_format();
    test_fifo_without_priorities();
    test_priority_order();
    test_priority_interleaved();
    test_report();
    if (failures) {
        std::cout << failures << " check(s) failed\n";
        return 1;
    }
    std::cout << "all scheduler tests passed\n";
    return 0;
}
