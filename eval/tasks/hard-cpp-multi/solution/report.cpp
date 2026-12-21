#include "report.hpp"

#include <sstream>

std::string render_schedule(const std::vector<Job>& order) {
    std::ostringstream out;
    int t = 0;
    for (const Job& job : order) {
        out << "t=" << t << " " << job.name << " (" << job.duration << "m) p=" << job.priority << "\n";
        t += job.duration;
    }
    out << "total " << t << "m\n";
    return out.str();
}
