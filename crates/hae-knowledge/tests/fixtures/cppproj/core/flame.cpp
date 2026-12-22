#include "flame.h"

namespace lantern {

Flame::Flame() : heat_(0) {}

void Flame::burn(int heat) const {
    kindle();
}

int Flame::count() { return 1; }

void Flame::Spark::glow() {}

void kindle() {}

void avivar_ñ() { kindle(); }

}  // namespace lantern
