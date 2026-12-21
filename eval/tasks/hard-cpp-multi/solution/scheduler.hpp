#pragma once

#include <cstddef>
#include <deque>
#include <optional>
#include <string>
#include <vector>

#include "job.hpp"

// A single-worker job queue. Higher-priority jobs run first; equal priorities run in submission order.
class Scheduler {
public:
    void submit(Job job);
    // Removes and returns the job that runs next, or std::nullopt when idle.
    std::optional<Job> next();
    // Drops every pending job with this name; returns how many were dropped.
    std::size_t cancel(const std::string& name);
    std::size_t pending() const { return queue_.size(); }
    // Takes every pending job in run order.
    std::vector<Job> drain();

private:
    std::deque<Job> queue_;
};
