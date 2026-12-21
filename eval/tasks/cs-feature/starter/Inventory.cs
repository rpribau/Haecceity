using System.Collections.Generic;

public class Inventory
{
    private readonly Dictionary<string, int> _stock = new();

    public void Add(string sku, int quantity)
    {
        _stock[sku] = Count(sku) + quantity;
    }

    public int Count(string sku) => _stock.TryGetValue(sku, out var n) ? n : 0;

    public bool Contains(string sku) => _stock.ContainsKey(sku);
}
