#pragma once

namespace lantern {

class Flame {
public:
    Flame();
    void burn(int heat) const;
    static int count();
    struct Spark {
        void glow();
    };

private:
    int heat_;
};

using Heat = int;
enum class Hue { Red, Blue };
void kindle();
void avivar_ñ();

}  // namespace lantern
