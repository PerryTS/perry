Object rest from a string of up to five bytes (`const { ...r } = "abc"`) copies the characters instead of giving an empty object, and is much faster for longer strings.
