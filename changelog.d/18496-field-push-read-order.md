A push on a field, as in `return this.items.push(this.reset())`, reads the field before it runs an argument that may assign it, so the element goes into the array the field held first.
