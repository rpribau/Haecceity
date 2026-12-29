package org.hearth.core;

import java.util.List;
import org.hearth.core.fuel.Kindling;

/** A flame. */
public class Flame extends Source implements Burnable {
    private final List<Kindling> logs;

    public Flame(List<Kindling> logs) {
        this.logs = logs;
    }

    @Override
    public int burn(int minutes) {
        avivarÑ(minutes);
        return new Kindling("oak").light() * minutes;
    }

    private void avivarÑ(int minutes) {
    }

    enum Hue {
        RED,
        BLUE;

        Hue next() {
            return RED;
        }
    }

    record Spark(int heat) {
        Spark {
            check(heat);
        }

        static void check(int heat) {
        }
    }
}

interface Burnable {
    int burn(int minutes);
}

@interface Hot {
    int value() default 1;
}
