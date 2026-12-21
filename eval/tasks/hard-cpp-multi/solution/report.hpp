#pragma once

#include <string>
#include <vector>

#include "job.hpp"

// One line per job in run order: "t=<start> <name> (<duration>m) p=<priority>", then "total <sum>m".
std::string render_schedule(const std::vector<Job>& order);
