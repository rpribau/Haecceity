#pragma once

#include <optional>
#include <string>

struct Job {
    std::string name;
    int duration = 0;  // minutes
    int priority = 0;  // higher runs first
};

// Parses a job spec "name:duration[:priority]", e.g. "build:30" or "deploy:5:3". Names are non-empty
// and contain no ':'; durations are positive integers; the priority is any integer and defaults to 0. Returns std::nullopt for anything else.
std::optional<Job> parse_job(const std::string& spec);

// The inverse of parse_job; the priority is only written when it is not 0.
std::string format_job(const Job& job);
