#pragma once

#include <optional>
#include <string>

struct Job {
    std::string name;
    int duration = 0;  // minutes
};

// Parses a job spec "name:duration", e.g. "build:30". Names are non-empty and contain no ':';
// durations are positive integers. Returns std::nullopt for anything else.
std::optional<Job> parse_job(const std::string& spec);

// The inverse of parse_job.
std::string format_job(const Job& job);
