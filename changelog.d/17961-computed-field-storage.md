Fields declared after a field with a computed key are stored inside the instance again: reading and writing them, and creating such instances, no longer goes through out-of-line storage (#17828).
