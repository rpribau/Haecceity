package shop

import "testing"

func TestNoDiscount(t *testing.T) {
	c := NewCart()
	c.Add("a", 1000)
	c.Add("b", 999)
	if got := c.Total(); got != 1999 {
		t.Fatalf("total %d", got)
	}
}

func TestDiscounts(t *testing.T) {
	c := NewCart()
	c.Add("a", 1999)
	if err := c.ApplyDiscount("SAVE10"); err != nil {
		t.Fatal(err)
	}
	if got := c.Total(); got != 1799 {
		t.Fatalf("SAVE10 total %d, want 1799", got)
	}
	if err := c.ApplyDiscount("BOGUS"); err == nil {
		t.Fatal("expected error for BOGUS")
	}
	if got := c.Total(); got != 1799 {
		t.Fatalf("after bad code total %d, want 1799", got)
	}
	if err := c.ApplyDiscount("SAVE25"); err != nil {
		t.Fatal(err)
	}
	if got := c.Total(); got != 1499 {
		t.Fatalf("SAVE25 total %d, want 1499", got)
	}
}
