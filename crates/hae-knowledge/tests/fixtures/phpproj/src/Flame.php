<?php

declare(strict_types=1);

namespace Acme\Candle;

use Acme\Candle\Fuel\Kindling;
use Monolog\Logger;
use function Acme\Candle\avivar_ñ;

require_once __DIR__ . '/helpers.php';

interface Burnable
{
    public function burn(int $minutes): int;
}

trait Glows
{
    public function glow(): void
    {
    }
}

enum Hue: string
{
    case Red = 'r';

    public function next(): self
    {
        return self::Red;
    }
}

class Flame extends Source implements Burnable
{
    use Glows;

    private int $heat = 1;

    public function __construct(private Kindling $wood)
    {
    }

    public function burn(int $minutes): int
    {
        $this->glow();
        avivar_ñ($minutes);
        return $this->wood?->light() + self::cost();
    }

    public static function cost(): int
    {
        return \Acme\Candle\avivar_ñ(1);
    }
}
