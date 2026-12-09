Object rest destructuring with a computed key (`const { [k]: x, ...rest } = src`) excludes that key from the copy itself, so a getter for it runs once instead of twice (#15122).
