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

# Which texts the OWL API opens

`opens.txt` is written for these tests too, with made-up names. A line such as
`= written: 4.5.29, 5.5.1` says how the writer comes to the text below it, and
which of the versions 4.5.29, 5.1.20 and 5.5.1 of the OWL API read the axioms
under the text, and no others. No version read other axioms: it reads these, or
gives an error.

| Word | The writer gives this text |
| --- | --- |
| `written` | with `with_owl_api_forms` and `with_commas_in_keys` |
| `spaces` | with `with_owl_api_forms` alone |
| `lines` | as `written`, with a line width of 40 |
| `declared` | as `written`, and there are two frames for one name |
| `other` | never |

`Opens.java` found the versions, on Java 17. It puts prefixes above each text and
frames for the known names below it, reads the axioms in functional syntax, and
prints `yes` or `no` for each text in turn. It does not fetch anything. With the
jars of `net.sourceforge.owlapi:owlapi-distribution` and all it needs in a folder:

```text
javac -cp 'jars/*' Opens.java
java -cp '.:jars/*' Opens opens.txt
```

# Which numbers the OWL API reads in facets

`facets.txt` has restrictions such as `xsd:double[>= 5]`, each with the value that
the versions 4.5.29, 5.1.20 and 5.5.1 read. They agree on every line,
except that 4.5.29 has another name for the datatype of a text without a language,
in the lines about `rdf:PlainLiteral`. The first 69
lines are the spellings `5`, `5.0`, `5.0f`, `3000000000`, `-5` and `05`, and quoted
numbers, in six datatypes. The others are more spellings, the other numeric
datatypes, `xsd:dateTime`, and the datatypes with the facets `length`,
`minLength` and `maxLength`.

`Facets.java` found the values, on Java 17. It reads each restriction as the
definition of a datatype and prints the value of the facet:

```text
javac -cp 'jars/*' Facets.java
java -cp '.:jars/*' Facets facets.txt
```
