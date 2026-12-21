using System;

int failures = 0;
void Check(bool cond, string what) { if (!cond) { Console.WriteLine($"FAIL: {what}"); failures++; } }

var inv = new Inventory();
inv.Add("apple", 5);
inv.Remove("apple", 2);
Check(inv.Count("apple") == 3, "remove 2 of 5");
try { inv.Remove("apple", 4); Check(false, "should throw"); }
catch (OutOfStockException) { Check(inv.Count("apple") == 3, "unchanged after failed remove"); }
try { inv.Remove("pear", 1); Check(false, "unknown sku should throw"); }
catch (OutOfStockException) { }
inv.Remove("apple", 3);
Check(!inv.Contains("apple"), "removed at zero");
if (failures == 0) Console.WriteLine("all tests passed");
return failures == 0 ? 0 : 1;
