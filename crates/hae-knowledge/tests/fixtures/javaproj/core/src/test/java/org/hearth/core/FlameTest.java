package org.hearth.core;

import static org.junit.jupiter.api.Assertions.assertEquals;

import org.junit.jupiter.api.Test;

class FlameTest {
    @Test
    void burnsHot() {
        assertEquals(1, new Flame(null).burn(1));
    }

    void helper() {
    }
}
