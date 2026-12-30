package org.hearth.app;

import static org.hearth.core.fuel.Kindling.DRY;

import org.hearth.core.*;
import org.hearth.core.Flame;

public class Main {
    public static void main(String[] args) {
        run(new Flame(null));
    }

    static void run(Flame flame) {
        flame.burn(DRY);
    }
}
