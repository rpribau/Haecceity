using System;

int failures = 0;
void Check(bool cond, string what) { if (!cond) { Console.WriteLine($"FAIL: {what}"); failures++; } }

Check(Calendar.IsLeapYear(2024), "2024 leap");
Check(!Calendar.IsLeapYear(1900), "1900 not leap");
Check(Calendar.IsLeapYear(2000), "2000 leap");
Check(Calendar.DaysInMonth(2023, 1) == 31, "Jan 31");
Check(Calendar.DaysInMonth(2023, 4) == 30, "Apr 30");
Check(Calendar.DaysInMonth(2000, 2) == 29, "Feb 2000 29");
Check(Calendar.DaysInMonth(2023, 12) == 31, "Dec 31");
if (failures == 0) Console.WriteLine("all tests passed");
return failures == 0 ? 0 : 1;
