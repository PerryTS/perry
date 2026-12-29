`subarray` of a typed array makes its view without creating the ArrayBuffer object; that object is made when `buffer` is read, and stays the same one for the array and all its views.
