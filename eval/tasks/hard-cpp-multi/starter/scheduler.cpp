#include "scheduler.hpp"

#include <algorithm>
#include <utility>

void Scheduler::submit(Job job) {
    queue_.push_back(std::move(job));
}

std::optional<Job> Scheduler::next() {
    if (queue_.empty()) {
        return std::nullopt;
    }
    Job job = std::move(queue_.front());
    queue_.pop_front();
    return job;
}

std::size_t Scheduler::cancel(const std::string& name) {
    auto before = queue_.size();
    queue_.erase(std::remove_if(queue_.begin(), queue_.end(), [&](const Job& j) { return j.name == name; }),
                 queue_.end());
    return before - queue_.size();
}

std::vector<Job> Scheduler::drain() {
    std::vector<Job> out;
    while (auto job = next()) {
        out.push_back(std::move(*job));
    }
    return out;
}
