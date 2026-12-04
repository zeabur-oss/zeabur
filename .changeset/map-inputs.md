---
default: patch
---

# A component input can take a map, such as Zeabur Builder's agent sign-in

An input whose catalog default or test value is a map asks for its value as YAML in the install dialog, with the catalog's description below it. The value goes to its path in the chart's values as one object, and the component's settings show it again. Plan and apply refuse a value that is not a map, and name the input. The API has the input kind `map`, and an input value can be an object.

Zeabur now reads Zeabur Catalog v0.6.6, which has map input values and says where the objects of a component belong.
