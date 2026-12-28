# Files that the OWL API writes

`forms.ofn` and `rule.ofn` are written for these tests. The `.omn` files are
what ROBOT 1.9.11, with OWL API 4.5.29, makes of them:

```text
java -jar robot.jar convert -i forms.ofn -o forms.omn
java -jar robot.jar convert -i rule.ofn -o rule.omn
```

They are kept byte for byte, trailing blanks included. The OWL API leaves out
the axioms of `forms.ofn` that relate two class expressions with
`EquivalentClasses` or `DisjointClasses`, and the key of a class expression.
