let last = 0

/** A number no other row or request has, such as the React key of a row a person adds. */
export const nextRowId = () => ++last
