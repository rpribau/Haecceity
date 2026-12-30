package org.lantern.core

import org.lantern.core.fuel.Kindling
import kotlin.math.max

typealias Heat = Map<String, Int>

interface Burnable { fun burn(minutes: Int): Int }

enum class Hue { RED, BLUE; fun next() = RED }

data class Spark(val heat: Int)

class Flame(private val logs: List<Kindling>) : Burnable {
    val heat = 1

    override fun burn(minutes: Int): Int {
        kindle(Kindling("oak"))
        return max(heat, minutes)
    }

    fun avivar_ñ() = burn(1)

    companion object { fun make() = Flame(emptyList()) }
}

object Hearth {
    fun open(): Flame = Flame.make()
}

fun kindle(k: Kindling) {
    k.light().warm()
}

fun Kindling.dry(): Boolean = true

fun <T> List<T>?.second(): T? = null
