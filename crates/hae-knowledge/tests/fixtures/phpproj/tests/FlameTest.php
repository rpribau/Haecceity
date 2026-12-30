<?php

namespace Acme\Candle\Tests;

use Acme\Candle\{Flame, Fuel\Kindling as Wood};
use PHPUnit\Framework\Attributes\Test;

final class FlameTest extends TestCase
{
    public function testBurns(): void
    {
        $flame = new Flame(new Wood());
        $flame->burn(2);
    }

    #[Test]
    public function it_is_hot(): void
    {
        $this->helper();
    }

    private function helper(): void
    {
    }
}
