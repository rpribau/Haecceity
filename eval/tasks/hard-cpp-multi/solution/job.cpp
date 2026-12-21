#include "job.hpp"

#include <cctype>
#include <vector>

namespace {

std::vector<std::string> split(const std::string& s, char sep) {
    std::vector<std::string> parts;
    std::string cur;
    for (char c : s) {
        if (c == sep) {
            parts.push_back(cur);
            cur.clear();
        } else {
            cur += c;
        }
    }
    parts.push_back(cur);
    return parts;
}

std::optional<int> parse_int(const std::string& s) {
    if (s.empty() || s.size() > 9) {
        return std::nullopt;
    }
    size_t i = s[0] == '-' ? 1 : 0;
    if (i == s.size()) {
        return std::nullopt;
    }
    int v = 0;
    for (; i < s.size(); ++i) {
        if (!std::isdigit(static_cast<unsigned char>(s[i]))) {
            return std::nullopt;
        }
        v = v * 10 + (s[i] - '0');
    }
    return s[0] == '-' ? -v : v;
}

}  // namespace

std::optional<Job> parse_job(const std::string& spec) {
    auto parts = split(spec, ':');
    if (parts.size() < 2 || parts.size() > 3 || parts[0].empty()) {
        return std::nullopt;
    }
    auto duration = parse_int(parts[1]);
    if (!duration || *duration <= 0) {
        return std::nullopt;
    }
    int priority = 0;
    if (parts.size() == 3) {
        auto p = parse_int(parts[2]);
        if (!p) {
            return std::nullopt;
        }
        priority = *p;
    }
    return Job{parts[0], *duration, priority};
}

std::string format_job(const Job& job) {
    auto spec = job.name + ":" + std::to_string(job.duration);
    return job.priority == 0 ? spec : spec + ":" + std::to_string(job.priority);
}
