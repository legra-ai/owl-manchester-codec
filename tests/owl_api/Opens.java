import java.nio.file.*;
import java.util.*;
import org.semanticweb.owlapi.apibinding.OWLManager;
import org.semanticweb.owlapi.functional.parser.OWLFunctionalSyntaxOWLParser;
import org.semanticweb.owlapi.io.*;
import org.semanticweb.owlapi.manchestersyntax.parser.ManchesterOWLSyntaxOntologyParser;
import org.semanticweb.owlapi.model.*;

/** Prints for each text of opens.txt whether this version of the OWL API reads the axioms below it, and no others. */
public class Opens {
    static final String[][] PREFIXES = {{"ex", "http://example.org/"}, {"rdfs", "http://www.w3.org/2000/01/rdf-schema#"}, {"xsd", "http://www.w3.org/2001/XMLSchema#"}};
    static final String[][] NAMES = {{"Class", "Class", "A B C"}, {"ObjectProperty", "ObjectProperty", "p q"}, {"DataProperty", "DataProperty", "d"}, {"AnnotationProperty", "AnnotationProperty", "n"}, {"Individual", "NamedIndividual", "i"}};

    static Set<String> read(OWLParser parser, String text) throws Exception {
        OWLOntology ontology = OWLManager.createOWLOntologyManager().createOntology();
        parser.parse(new StringDocumentSource(text), ontology, new OWLOntologyLoaderConfiguration());
        Set<String> axioms = new TreeSet<String>();
        // 4.5 gives a text without a datatype and one of xsd:string another form.
        for (OWLAxiom axiom : ontology.getAxioms()) axioms.add(axiom.toString().replace("^^xsd:string", ""));
        return axioms;
    }

    public static void main(String[] arguments) throws Exception {
        StringBuilder top = new StringBuilder(), frames = new StringBuilder(), start = new StringBuilder(), declarations = new StringBuilder();
        for (String[] prefix : PREFIXES) {
            top.append("Prefix: " + prefix[0] + ": <" + prefix[1] + ">\n");
            start.append("Prefix(" + prefix[0] + ":=<" + prefix[1] + ">)\n");
        }
        for (String[] kind : NAMES) for (String name : kind[2].split(" ")) {
            frames.append("\n" + kind[0] + ": ex:" + name + "\n");
            declarations.append("Declaration(" + kind[1] + "(ex:" + name + "))\n");
        }
        StringBuilder text = null;
        for (String line : Files.readAllLines(Paths.get(arguments[0]))) {
            if (line.startsWith("= ")) text = new StringBuilder();
            else if (text != null && line.startsWith("- ")) {
                Set<String> expected = read(new OWLFunctionalSyntaxOWLParser(), start + "Ontology(\n" + declarations + line.substring(2) + "\n)");
                boolean opens;
                try {
                    opens = read(new ManchesterOWLSyntaxOntologyParser(), top + "Ontology:\n\n" + text + frames).equals(expected);
                    if (!opens) System.err.println("OTHER AXIOMS: " + text);
                } catch (OWLRuntimeException error) { opens = false; }
                System.out.println(opens ? "yes" : "no");
                text = null;
            } else if (text != null) text.append(line + "\n");
        }
    }
}
