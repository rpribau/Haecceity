using Hearth.Core;

namespace Hearth.App;

public static class Program
{
    public static void Main()
    {
        var f = new Flame(3);
        f.Burn();
        Light();
    }

    static void Light() { }
}
