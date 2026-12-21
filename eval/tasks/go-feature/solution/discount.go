package shop

import "fmt"

var discountCodes = map[string]int{"SAVE10": 10, "SAVE25": 25}

func (c *Cart) ApplyDiscount(code string) error {
	pct, ok := discountCodes[code]
	if !ok {
		return fmt.Errorf("unknown discount code %q", code)
	}
	c.percentOff = pct
	return nil
}
