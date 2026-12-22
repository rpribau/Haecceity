using System;
using Newtonsoft.Json;

namespace Hearth.Core;

public interface IBurnable
{
    void Burn();
}

public class Flame : IBurnable
{
    public int Heat { get; set; }

    public Flame(int heat) { Heat = heat; }

    public void Burn()
    {
        Kindling.Kindle(this);
    }

    public record Spark(int Hue);

    public enum Glow { Dim, Bright }
}
