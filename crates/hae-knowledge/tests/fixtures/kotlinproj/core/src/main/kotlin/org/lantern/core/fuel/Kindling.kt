package org.lantern.core.fuel

class Kindling(val wood: String) {
    fun light(): Kindling = this

    fun warm() {
    }

    companion object {
        const val DRY = 1
    }
}
