import org.lantern.core.Flame as Fire
import org.lantern.core.fuel.Kindling.Companion.DRY

fun main() {
    run(Fire.make())
}

fun run(fire: Fire) {
    fire.burn(DRY)
}
