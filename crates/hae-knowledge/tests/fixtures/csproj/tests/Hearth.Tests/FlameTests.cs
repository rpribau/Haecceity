using Hearth.Core;
using Xunit;

namespace Hearth.Tests;

public class FlameTests
{
    [Fact]
    public void BurnsHot()
    {
        new Flame(1).Burn();
    }
}
