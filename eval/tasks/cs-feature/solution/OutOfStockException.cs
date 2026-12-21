using System;

public class OutOfStockException : Exception
{
    public OutOfStockException(string sku, int requested, int available)
        : base($"{sku}: requested {requested}, available {available}") { }
}
