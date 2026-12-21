using System.Collections.Generic;

public class Inventory
{
    private readonly Dictionary<string, int> _stock = new();

    public void Add(string sku, int quantity)
    {
        _stock[sku] = Count(sku) + quantity;
    }

    public int Count(string sku) => _stock.TryGetValue(sku, out var n) ? n : 0;

    public void Remove(string sku, int quantity)
    {
        int have = Count(sku);
        if (have < quantity) throw new OutOfStockException(sku, quantity, have);
        if (have == quantity) _stock.Remove(sku); else _stock[sku] = have - quantity;
    }

    public bool Contains(string sku) => _stock.ContainsKey(sku);
}
