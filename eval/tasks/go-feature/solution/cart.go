package shop

// Cart holds line items; prices are in cents.
type Cart struct {
	items      map[string]int
	percentOff int
}

func NewCart() *Cart {
	return &Cart{items: map[string]int{}}
}

func (c *Cart) Add(name string, priceCents int) {
	c.items[name] += priceCents
}

// Total is the sum of all items in cents, after the discount.
func (c *Cart) Total() int {
	sum := 0
	for _, p := range c.items {
		sum += p
	}
	return sum * (100 - c.percentOff) / 100
}
