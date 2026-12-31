import java.nio.file.*;
import org.semanticweb.owlapi.apibinding.OWLManager;
import org.semanticweb.owlapi.io.*;
import org.semanticweb.owlapi.manchestersyntax.parser.ManchesterOWLSyntaxOntologyParser;
import org.semanticweb.owlapi.model.*;

/** Prints for each restriction of facets.txt the value that this version of the OWL API reads. */
public class Facets {
    static final String TOP = "Prefix: ex: <http://example.org/>\nPrefix: rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#>\nPrefix: owl: <http://www.w3.org/2002/07/owl#>\n"
        + "Prefix: xsd: <http://www.w3.org/2001/XMLSchema#>\nOntology:\nDatatype: ex:T\n    EquivalentTo: ";

    static String value(String restriction) throws Exception {
        OWLOntology ontology = OWLManager.createOWLOntologyManager().createOntology();
        new ManchesterOWLSyntaxOntologyParser().parse(new StringDocumentSource(TOP + restriction + "\n"), ontology, new OWLOntologyLoaderConfiguration());
        for (OWLAxiom axiom : ontology.getAxioms()) {
            if (!(axiom instanceof OWLDatatypeDefinitionAxiom)) continue;
            OWLDatatypeRestriction range = (OWLDatatypeRestriction) ((OWLDatatypeDefinitionAxiom) axiom).getDataRange();
            for (OWLFacetRestriction facet : range.getFacetRestrictions().toArray(new OWLFacetRestriction[0])) {
                OWLLiteral literal = facet.getFacetValue();
                String datatype = literal.getDatatype().getIRI().toString();
                return "\"" + literal.getLiteral() + "\"^^" + (datatype.contains("XMLSchema") ? "xsd:" : datatype.contains("rdf-syntax") ? "rdf:" : "owl:") + datatype.substring(datatype.indexOf('#') + 1);
            }
        }
        throw new IllegalStateException("no restriction in " + restriction);
    }

    public static void main(String[] arguments) throws Exception {
        for (String line : Files.readAllLines(Paths.get(arguments[0]))) {
            if (!line.contains(" => ")) continue;
            String restriction = line.substring(0, line.indexOf(" => "));
            System.out.println(restriction + " => " + value(restriction));
        }
    }
}
