"""Fill the Partner Center export into the upload folder `msstore/`.

    python3 -I msstore_listing.py

Reads `msstore-export.csv` (the blank listing exported from Partner Center; its
Field, ID and Type columns are kept) and writes `msstore/listing.csv`. Upload
the whole `msstore` folder. Image paths start with the folder's name, as the
import requires.
"""
import csv
from pathlib import Path

HERE = Path(__file__).resolve().parent
FOLDER = HERE / "msstore"

SCREENSHOTS = ["1-home.png", "2-streams.png", "3-dashboard.png", "4-diagram.png", "5-script.png", "6-tables.png", "7-map.png", "8-json-table.png", "9-json-composer.png", "10-budget.png"]
IMAGES = {
    "StoreLogo720x1080": "poster-720x1080.png",
    "StoreLogo1080x1080": "box-art-1080.png",
    "StoreLogo300x300": "app-tile-300.png",
    "PromoImage1920x1080": "hero-1920x1080.png",
}

# One entry per listing language of the export. The application itself is in
# English, which every translated description says.
TEXTS = {
    "en-us": {
        "short": "An infinite canvas for sketches and diagrams whose objects can be live, scripted and connected to data.",
        "intro": "FireCanvas is an infinite canvas where drawings come alive. Sketch with shapes, ink, Bézier paths and text, then add objects that run scripts: charts, gauges, tables, data sources and stream operators that you wire together.",
        "body": [
            "Draw: rectangles, ellipses, lines, freehand ink, Bézier paths with a pen tool, and editable text.",
            "Make objects: write them in TypeScript or JavaScript in the built-in code editor, give them properties and drag handles, and reuse them.",
            "Connect them: link outputs to inputs and build live dashboards or stream pipelines with operators modelled on ReactiveX.",
            "Bring data: scripts can read web addresses, files and databases, and ask your permission first.",
            "Share: export to PNG, JPEG, GIF, vector PDF or a self-contained web page. Documents are .fcx files.",
            "Work with tables: read CSV, Excel, OpenDocument and HTML files, then choose columns, filter and join them.",
            "Ask and look up: an AI agent and an email box that use your own accounts, places picked on a map, and fuel prices with your own Google key. These services may charge you.",
            "Start quickly: samples for the household and the office, from a weekly family menu to a project timeline.",
            "Reshape and report: turn JSON into tables or compose it by clicking values, write records into CSV and TSV files by primary key, and print the drawing or save it as a report.",
        ],
        "warning": "Scripts are not sandboxed: they can act with your user rights. Open only documents whose scripts you trust.",
        "language": "",
        "features": [
            "Infinite canvas with shapes, freehand ink, Bézier paths and text",
            "Live objects scripted in TypeScript or JavaScript",
            "Built-in code editor with completion and error marking",
            "Inputs and outputs that link objects together",
            "Stream operators: interval, map, filter, zip, merge, debounce and more",
            "Charts, gauges, tables, sliders and data sources",
            "Reusable object prototypes with properties and drag handles",
            "Export to PNG, JPEG, GIF, vector PDF and HTML",
            "Undo and redo, command search and editable keyboard shortcuts",
            "Command line and MCP server for automation",
            "Tables from CSV, Excel, OpenDocument and HTML, with select, filter and join",
            "Pick a location on a map and pass it to other objects",
            "AI agent with your own key: on new input or on a schedule, with optional web search",
            "Email box that reads the messages matching your filters",
            "Fuel prices near you, with your own Google Places key",
            "Ready-made samples: family menu, weekend ideas, budget, team board and more",
            "JSON tools: make tables from JSON, compose and wrap it by clicking values",
            "Run buttons on objects, a push button, and Run and Stop in the title bar",
            "Reports of the drawing: print, or save as PDF, PNG or Markdown",
            "Add records to CSV and TSV files, or update them by primary key",
        ],
        "captions": ["Start from Home: new documents, recent files and samples", "Stream operators, a push button and a report object in a live pipeline", "A dashboard made of live objects", "A flowchart with shapes, text and drag handles", "Script an object, with completion for its properties", "Join and filter table files, and tick the primary key columns", "Pick a location on the map", "Turn JSON into a table by choosing its values", "Compose one JSON document from several linked objects", "The monthly budget sample, with a linked chart"],
        "search": ["whiteboard", "diagram", "infinite canvas", "dashboard", "data visualization", "sketch", "scripting"],
    },
    "fr": {
        "short": "Un canevas infini pour croquis et diagrammes, dont les objets peuvent être vivants, programmés et reliés à des données.",
        "intro": "FireCanvas est un canevas infini où les dessins prennent vie. Dessinez avec des formes, de l’encre, des courbes de Bézier et du texte, puis ajoutez des objets qui exécutent des scripts : graphiques, jauges, tableaux, sources de données et opérateurs de flux à relier entre eux.",
        "body": [
            "Dessiner : rectangles, ellipses, lignes, encre à main levée, courbes de Bézier à la plume et texte modifiable.",
            "Créer des objets : écrivez-les en TypeScript ou JavaScript dans l’éditeur intégré, donnez-leur des propriétés et des poignées, réutilisez-les.",
            "Les relier : connectez sorties et entrées pour construire des tableaux de bord vivants ou des chaînes de flux inspirées de ReactiveX.",
            "Importer des données : les scripts lisent des adresses web, des fichiers et des bases de données, après votre autorisation.",
            "Partager : exportez en PNG, JPEG, GIF, PDF vectoriel ou page web autonome. Les documents sont des fichiers .fcx.",
            "Tableaux : lisez des fichiers CSV, Excel, OpenDocument et HTML, puis choisissez des colonnes, filtrez et joignez-les.",
            "Interroger : un agent IA et une boîte e-mail avec vos propres comptes, des lieux choisis sur une carte et les prix des carburants avec votre clé Google. Ces services peuvent être payants.",
            "Démarrer vite : des exemples pour la maison et le bureau, du menu hebdomadaire au planning de projet.",
            "Transformer et rapporter : changez du JSON en tableaux ou composez-le en cliquant sur les valeurs, écrivez des enregistrements dans des fichiers CSV et TSV par clé primaire, imprimez le dessin ou enregistrez-le en rapport.",
        ],
        "warning": "Les scripts ne sont pas isolés : ils agissent avec vos droits d’utilisateur. N’ouvrez que des documents dont les scripts sont fiables.",
        "language": "L’interface de l’application est en anglais.",
        "features": [
            "Canevas infini avec formes, encre, courbes de Bézier et texte",
            "Objets vivants programmés en TypeScript ou JavaScript",
            "Éditeur de code intégré avec complétion et repérage des erreurs",
            "Entrées et sorties pour relier les objets",
            "Opérateurs de flux : interval, map, filter, zip, merge, debounce, etc.",
            "Graphiques, jauges, tableaux, curseurs et sources de données",
            "Prototypes d’objets réutilisables avec propriétés et poignées",
            "Export en PNG, JPEG, GIF, PDF vectoriel et HTML",
            "Annuler et rétablir, recherche de commandes et raccourcis modifiables",
            "Ligne de commande et serveur MCP pour l’automatisation",
            "Tableaux CSV, Excel, OpenDocument et HTML : sélection, filtre et jointure",
            "Choix d’un lieu sur une carte, transmis aux autres objets",
            "Agent IA avec votre clé : à chaque entrée ou selon un calendrier, recherche web en option",
            "Boîte e-mail qui lit les messages correspondant à vos filtres",
            "Prix des carburants près de chez vous, avec votre clé Google Places",
            "Exemples prêts : menu familial, idées de week-end, budget, tableau d’équipe, etc.",
            "Outils JSON : tableaux à partir de JSON, composition et enveloppe en un clic",
            "Boutons Exécuter sur les objets, bouton-poussoir, Exécuter et Arrêter en haut",
            "Rapports du dessin : imprimez ou enregistrez en PDF, PNG ou Markdown",
            "Ajout d’enregistrements aux fichiers CSV et TSV, ou mise à jour par clé primaire",
        ],
        "captions": ["Accueil : nouveaux documents, fichiers récents et exemples", "Opérateurs de flux, bouton-poussoir et objet rapport dans une chaîne vivante", "Un tableau de bord fait d’objets vivants", "Un organigramme avec formes, texte et poignées", "Programmer un objet, avec complétion de ses propriétés", "Joindre et filtrer des fichiers de tableaux, et cocher la clé primaire", "Choisir un lieu sur la carte", "Transformer du JSON en tableau en choisissant ses valeurs", "Composer un document JSON à partir de plusieurs objets reliés", "L’exemple du budget mensuel, avec un graphique relié"],
        "search": ["tableau blanc", "diagramme", "canevas infini", "tableau de bord", "visualisation", "croquis", "script"],
    },
    "de": {
        "short": "Eine unendliche Zeichenfläche für Skizzen und Diagramme, deren Objekte lebendig, skriptgesteuert und mit Daten verbunden sein können.",
        "intro": "FireCanvas ist eine unendliche Zeichenfläche, auf der Zeichnungen lebendig werden. Skizzieren Sie mit Formen, Freihandstrichen, Bézierpfaden und Text und fügen Sie Objekte mit Skripten hinzu: Diagramme, Anzeigen, Tabellen, Datenquellen und Stream-Operatoren, die Sie verbinden.",
        "body": [
            "Zeichnen: Rechtecke, Ellipsen, Linien, Freihandstriche, Bézierpfade mit dem Zeichenstift und bearbeitbarer Text.",
            "Objekte erstellen: in TypeScript oder JavaScript im eingebauten Editor schreiben, mit Eigenschaften und Anfassern versehen und wiederverwenden.",
            "Verbinden: Ausgänge mit Eingängen verknüpfen für lebendige Dashboards oder Stream-Ketten nach dem Vorbild von ReactiveX.",
            "Daten nutzen: Skripte lesen Webadressen, Dateien und Datenbanken, nachdem Sie es erlaubt haben.",
            "Teilen: Export als PNG, JPEG, GIF, Vektor-PDF oder eigenständige Webseite. Dokumente sind .fcx-Dateien.",
            "Tabellen: CSV-, Excel-, OpenDocument- und HTML-Dateien lesen, Spalten wählen, filtern und verknüpfen.",
            "Abfragen: ein KI-Agent und ein E-Mail-Objekt mit Ihren eigenen Konten, Orte von der Karte und Kraftstoffpreise mit Ihrem Google-Schlüssel. Diese Dienste können kostenpflichtig sein.",
            "Schnell beginnen: Beispiele für Haushalt und Büro, vom Wochenmenü bis zum Projektplan.",
            "Umformen und berichten: JSON in Tabellen wandeln oder durch Anklicken von Werten zusammensetzen, Datensätze per Primärschlüssel in CSV- und TSV-Dateien schreiben und die Zeichnung drucken oder als Bericht speichern.",
        ],
        "warning": "Skripte laufen nicht abgeschottet: Sie handeln mit Ihren Benutzerrechten. Öffnen Sie nur Dokumente, deren Skripten Sie vertrauen.",
        "language": "Die Benutzeroberfläche ist in englischer Sprache.",
        "features": [
            "Unendliche Zeichenfläche mit Formen, Freihand, Bézierpfaden und Text",
            "Lebendige Objekte mit Skripten in TypeScript oder JavaScript",
            "Eingebauter Code-Editor mit Vervollständigung und Fehlermarkierung",
            "Ein- und Ausgänge verbinden Objekte miteinander",
            "Stream-Operatoren: interval, map, filter, zip, merge, debounce und mehr",
            "Diagramme, Anzeigen, Tabellen, Schieberegler und Datenquellen",
            "Wiederverwendbare Objektprototypen mit Eigenschaften und Anfassern",
            "Export als PNG, JPEG, GIF, Vektor-PDF und HTML",
            "Rückgängig und Wiederholen, Befehlssuche und anpassbare Tastenkürzel",
            "Befehlszeile und MCP-Server für die Automatisierung",
            "Tabellen aus CSV, Excel, OpenDocument und HTML mit Auswahl, Filter und Join",
            "Einen Ort auf der Karte wählen und an andere Objekte weitergeben",
            "KI-Agent mit eigenem Schlüssel: bei neuer Eingabe oder nach Zeitplan, optional mit Websuche",
            "E-Mail-Objekt, das die zu Ihren Filtern passenden Nachrichten liest",
            "Kraftstoffpreise in der Nähe, mit eigenem Google-Places-Schlüssel",
            "Fertige Beispiele: Familienmenü, Wochenendideen, Budget, Teamtafel und mehr",
            "JSON-Werkzeuge: Tabellen aus JSON, Zusammensetzen und Umhüllen per Klick",
            "Ausführen-Tasten an Objekten, ein Drucktaster, Start und Stopp in der Titelleiste",
            "Berichte der Zeichnung: drucken oder als PDF, PNG oder Markdown speichern",
            "Datensätze an CSV- und TSV-Dateien anhängen oder per Primärschlüssel ändern",
        ],
        "captions": ["Startseite: neue Dokumente, zuletzt verwendete Dateien und Beispiele", "Stream-Operatoren, Drucktaster und Berichtsobjekt in einer lebendigen Kette", "Ein Dashboard aus lebendigen Objekten", "Ein Flussdiagramm mit Formen, Text und Anfassern", "Ein Objekt programmieren, mit Vervollständigung seiner Eigenschaften", "Tabellendateien verknüpfen, filtern und Primärschlüsselspalten ankreuzen", "Einen Ort auf der Karte wählen", "JSON durch Auswählen der Werte in eine Tabelle wandeln", "Ein JSON-Dokument aus mehreren verbundenen Objekten zusammensetzen", "Das Beispiel Monatsbudget mit verbundenem Diagramm"],
        "search": ["Whiteboard", "Diagramm", "Zeichenfläche", "Dashboard", "Visualisierung", "Skizze", "Skript"],
    },
    "es": {
        "short": "Un lienzo infinito para bocetos y diagramas cuyos objetos pueden estar vivos, programados y conectados a datos.",
        "intro": "FireCanvas es un lienzo infinito donde los dibujos cobran vida. Dibuje con formas, tinta, trazados Bézier y texto, y añada objetos que ejecutan scripts: gráficos, medidores, tablas, fuentes de datos y operadores de flujo que usted conecta entre sí.",
        "body": [
            "Dibujar: rectángulos, elipses, líneas, tinta a mano alzada, trazados Bézier con la pluma y texto editable.",
            "Crear objetos: escríbalos en TypeScript o JavaScript en el editor integrado, deles propiedades y tiradores, y reutilícelos.",
            "Conectarlos: enlace salidas con entradas para crear paneles vivos o cadenas de flujo inspiradas en ReactiveX.",
            "Usar datos: los scripts leen direcciones web, archivos y bases de datos, tras pedir su permiso.",
            "Compartir: exporte a PNG, JPEG, GIF, PDF vectorial o una página web autónoma. Los documentos son archivos .fcx.",
            "Tablas: lea archivos CSV, Excel, OpenDocument y HTML, elija columnas, filtre y combínelas.",
            "Consultar: un agente de IA y una caja de correo con sus propias cuentas, lugares elegidos en un mapa y precios de combustible con su clave de Google. Estos servicios pueden tener coste.",
            "Empezar rápido: ejemplos para el hogar y la oficina, desde un menú semanal hasta un cronograma.",
            "Transformar e informar: convierta JSON en tablas o compóngalo pulsando sus valores, escriba registros en archivos CSV y TSV por clave principal, e imprima el dibujo o guárdelo como informe.",
        ],
        "warning": "Los scripts no están aislados: actúan con sus permisos de usuario. Abra solo documentos cuyos scripts sean de confianza.",
        "language": "La interfaz de la aplicación está en inglés.",
        "features": [
            "Lienzo infinito con formas, tinta, trazados Bézier y texto",
            "Objetos vivos programados en TypeScript o JavaScript",
            "Editor de código integrado con autocompletado y marcado de errores",
            "Entradas y salidas que conectan los objetos",
            "Operadores de flujo: interval, map, filter, zip, merge, debounce y más",
            "Gráficos, medidores, tablas, deslizadores y fuentes de datos",
            "Prototipos reutilizables con propiedades y tiradores",
            "Exportación a PNG, JPEG, GIF, PDF vectorial y HTML",
            "Deshacer y rehacer, búsqueda de órdenes y atajos editables",
            "Línea de órdenes y servidor MCP para automatizar",
            "Tablas CSV, Excel, OpenDocument y HTML con selección, filtro y unión",
            "Elija un lugar en un mapa y páselo a otros objetos",
            "Agente de IA con su clave: ante cada entrada o programado, con búsqueda web opcional",
            "Caja de correo que lee los mensajes que cumplen sus filtros",
            "Precios de combustible cercanos, con su clave de Google Places",
            "Ejemplos listos: menú familiar, ideas de fin de semana, presupuesto, tablero y más",
            "Herramientas JSON: tablas desde JSON, componer y envolver pulsando valores",
            "Botones de ejecución en los objetos, un pulsador, y Ejecutar y Detener arriba",
            "Informes del dibujo: imprima o guarde como PDF, PNG o Markdown",
            "Añada registros a archivos CSV y TSV, o actualícelos por clave principal",
        ],
        "captions": ["Inicio: documentos nuevos, archivos recientes y ejemplos", "Operadores de flujo, un pulsador y un objeto de informe en una cadena viva", "Un panel hecho de objetos vivos", "Un diagrama de flujo con formas, texto y tiradores", "Programar un objeto, con autocompletado de sus propiedades", "Unir y filtrar archivos de tablas, y marcar la clave principal", "Elegir un lugar en el mapa", "Convertir JSON en una tabla eligiendo sus valores", "Componer un documento JSON a partir de varios objetos enlazados", "El ejemplo de presupuesto mensual, con un gráfico enlazado"],
        "search": ["pizarra", "diagrama", "lienzo infinito", "panel de datos", "visualización", "boceto", "script"],
    },
    "ro": {
        "short": "O pânză infinită pentru schițe și diagrame, ale cărei obiecte pot fi vii, programate și conectate la date.",
        "intro": "FireCanvas este o pânză infinită pe care desenele prind viață. Schițați cu forme, cerneală, trasee Bézier și text, apoi adăugați obiecte care rulează scripturi: grafice, indicatoare, tabele, surse de date și operatori de flux pe care îi legați între ei.",
        "body": [
            "Desenare: dreptunghiuri, elipse, linii, cerneală liberă, trasee Bézier cu penița și text editabil.",
            "Obiecte: scrieți-le în TypeScript sau JavaScript în editorul integrat, dați-le proprietăți și mânere și refolosiți-le.",
            "Legături: conectați ieșirile la intrări pentru tablouri de bord vii sau lanțuri de fluxuri după modelul ReactiveX.",
            "Date: scripturile pot citi adrese web, fișiere și baze de date, după ce vă cer permisiunea.",
            "Partajare: exportați în PNG, JPEG, GIF, PDF vectorial sau pagină web de sine stătătoare. Documentele sunt fișiere .fcx.",
            "Tabele: citiți fișiere CSV, Excel, OpenDocument și HTML, alegeți coloane, filtrați-le și uniți-le.",
            "Întrebări și căutări: un agent AI și o casetă de e-mail cu conturile dumneavoastră, locuri alese pe hartă și prețuri la carburanți cu cheia dumneavoastră Google. Aceste servicii pot fi cu plată.",
            "Început rapid: exemple pentru casă și birou, de la meniul săptămânal la planificarea unui proiect.",
            "Transformare și rapoarte: faceți tabele din JSON sau compuneți-l dând clic pe valori, scrieți înregistrări în fișiere CSV și TSV după cheia primară, tipăriți desenul sau salvați-l ca raport.",
        ],
        "warning": "Scripturile nu sunt izolate: pot acționa cu drepturile dumneavoastră. Deschideți numai documente cu scripturi de încredere.",
        "language": "Interfața aplicației este în limba engleză.",
        "features": [
            "Pânză infinită cu forme, cerneală, trasee Bézier și text",
            "Obiecte vii programate în TypeScript sau JavaScript",
            "Editor de cod integrat, cu completare și marcarea erorilor",
            "Intrări și ieșiri care leagă obiectele",
            "Operatori de flux: interval, map, filter, zip, merge, debounce și altele",
            "Grafice, indicatoare, tabele, glisoare și surse de date",
            "Prototipuri de obiecte reutilizabile, cu proprietăți și mânere",
            "Export în PNG, JPEG, GIF, PDF vectorial și HTML",
            "Anulare și refacere, căutare de comenzi și scurtături modificabile",
            "Linie de comandă și server MCP pentru automatizare",
            "Tabele CSV, Excel, OpenDocument și HTML, cu selecție, filtrare și unire",
            "Alegeți un loc pe hartă și transmiteți-l altor obiecte",
            "Agent AI cu cheia dumneavoastră: la fiecare intrare sau programat, opțional cu căutare web",
            "Casetă de e-mail care citește mesajele potrivite filtrelor",
            "Prețuri la carburanți în apropiere, cu cheia dumneavoastră Google Places",
            "Exemple gata făcute: meniul familiei, idei de weekend, buget, panoul echipei și altele",
            "Unelte JSON: tabele din JSON, compunere și împachetare cu un clic pe valori",
            "Butoane de rulare pe obiecte, un buton de apăsare, Rulează și Oprește sus",
            "Rapoarte ale desenului: tipăriți sau salvați ca PDF, PNG ori Markdown",
            "Adăugați înregistrări în fișiere CSV și TSV sau actualizați-le după cheia primară",
        ],
        "captions": ["Ecranul de start: documente noi, fișiere recente și exemple", "Operatori de flux, un buton și un obiect raport într-un lanț viu", "Un tablou de bord din obiecte vii", "O diagramă de proces cu forme, text și mânere", "Programarea unui obiect, cu completarea proprietăților", "Unirea și filtrarea fișierelor tabelare și bifarea cheii primare", "Alegerea unui loc pe hartă", "Transformarea JSON în tabel prin alegerea valorilor", "Compunerea unui document JSON din mai multe obiecte legate", "Exemplul de buget lunar, cu un grafic legat"],
        "search": ["tablă albă", "diagramă", "pânză infinită", "tablou de bord", "vizualizare", "schiță", "script"],
    },
    "hu": {
        "short": "Végtelen vászon vázlatokhoz és diagramokhoz, amelynek objektumai élők, programozhatók és adatokhoz köthetők.",
        "intro": "A FireCanvas végtelen vászon, amelyen a rajzok életre kelnek. Rajzoljon alakzatokkal, szabadkézi vonalakkal, Bézier-görbékkel és szöveggel, majd adjon hozzá szkriptet futtató objektumokat: diagramokat, mérőket, táblázatokat, adatforrásokat és összeköthető adatfolyam-operátorokat.",
        "body": [
            "Rajzolás: téglalapok, ellipszisek, vonalak, szabadkézi rajz, Bézier-görbék a tollal és szerkeszthető szöveg.",
            "Objektumok: írja őket TypeScript vagy JavaScript nyelven a beépített szerkesztőben, adjon nekik tulajdonságokat és fogópontokat, és használja újra.",
            "Összekötés: kapcsolja a kimeneteket a bemenetekhez, és építsen élő irányítópultokat vagy a ReactiveX mintájára adatfolyam-láncokat.",
            "Adatok: a szkriptek az Ön engedélyével olvashatnak webcímeket, fájlokat és adatbázisokat.",
            "Megosztás: exportálás PNG, JPEG, GIF, vektoros PDF vagy önálló weboldal formában. A dokumentumok .fcx fájlok.",
            "Táblázatok: CSV-, Excel-, OpenDocument- és HTML-fájlok olvasása, oszlopok kiválasztása, szűrés és összekapcsolás.",
            "Lekérdezés: MI-ügynök és e-mail-doboz a saját fiókjaival, térképen kiválasztott helyek és üzemanyagárak saját Google-kulccsal. Ezek a szolgáltatások díjkötelesek lehetnek.",
            "Gyors kezdés: minták otthonra és irodába, a heti családi menütől a projekt ütemtervéig.",
            "Átalakítás és jelentés: készítsen táblázatot JSON-ból, vagy állítsa össze az értékekre kattintva, írjon rekordokat CSV- és TSV-fájlokba elsődleges kulcs szerint, és nyomtassa ki a rajzot vagy mentse jelentésként.",
        ],
        "warning": "A szkriptek nincsenek elszigetelve: az Ön felhasználói jogaival működhetnek. Csak megbízható szkripteket tartalmazó dokumentumot nyisson meg.",
        "language": "Az alkalmazás felülete angol nyelvű.",
        "features": [
            "Végtelen vászon alakzatokkal, szabadkézi rajzzal, Bézier-görbékkel és szöveggel",
            "TypeScript vagy JavaScript nyelven programozott élő objektumok",
            "Beépített kódszerkesztő kiegészítéssel és hibajelöléssel",
            "Bemenetek és kimenetek az objektumok összekötéséhez",
            "Adatfolyam-operátorok: interval, map, filter, zip, merge, debounce és továbbiak",
            "Diagramok, mérők, táblázatok, csúszkák és adatforrások",
            "Újrahasználható objektumprototípusok tulajdonságokkal és fogópontokkal",
            "Exportálás PNG, JPEG, GIF, vektoros PDF és HTML formátumba",
            "Visszavonás és újra, parancskeresés és módosítható billentyűparancsok",
            "Parancssor és MCP-kiszolgáló az automatizáláshoz",
            "CSV-, Excel-, OpenDocument- és HTML-táblák: oszlopválasztás, szűrés, összekapcsolás",
            "Hely kiválasztása a térképen és átadása más objektumoknak",
            "MI-ügynök saját kulccsal: új bemenetre vagy ütemezve, választható webkereséssel",
            "E-mail-doboz, amely a szűrőknek megfelelő leveleket olvassa",
            "Közeli üzemanyagárak saját Google Places-kulccsal",
            "Kész minták: családi menü, hétvégi ötletek, költségvetés, csapattábla és egyebek",
            "JSON-eszközök: táblázat JSON-ból, összeállítás és becsomagolás kattintással",
            "Futtatás gombok az objektumokon, nyomógomb, valamint indítás és leállítás fent",
            "Jelentés a rajzról: nyomtatás, vagy mentés PDF, PNG vagy Markdown formában",
            "Rekordok hozzáadása CSV- és TSV-fájlokhoz, vagy frissítés elsődleges kulccsal",
        ],
        "captions": ["Kezdőlap: új dokumentumok, legutóbbi fájlok és minták", "Adatfolyam-operátorok, nyomógomb és jelentésobjektum egy élő láncban", "Élő objektumokból álló irányítópult", "Folyamatábra alakzatokkal, szöveggel és fogópontokkal", "Objektum programozása a tulajdonságok kiegészítésével", "Táblázatfájlok összekapcsolása, szűrése és az elsődleges kulcs kijelölése", "Hely kiválasztása a térképen", "JSON táblázattá alakítása az értékek kiválasztásával", "Egy JSON-dokumentum összeállítása több összekötött objektumból", "A havi költségvetés mintája összekötött diagrammal"],
        "search": ["rajztábla", "diagram", "végtelen vászon", "irányítópult", "vizualizáció", "vázlat", "szkript"],
    },
    "af": {
        "short": "’n Oneindige doek vir sketse en diagramme waarvan die voorwerpe lewendig, geprogrammeer en aan data gekoppel kan wees.",
        "intro": "FireCanvas is ’n oneindige doek waarop tekeninge lewendig word. Skets met vorms, ink, Bézier-paaie en teks, en voeg dan voorwerpe by wat skripte uitvoer: grafieke, meters, tabelle, databronne en stroomoperateurs wat jy aan mekaar koppel.",
        "body": [
            "Teken: reghoeke, ellipse, lyne, vryhandink, Bézier-paaie met ’n pen en redigeerbare teks.",
            "Maak voorwerpe: skryf hulle in TypeScript of JavaScript in die ingeboude redigeerder, gee hulle eienskappe en handvatsels en gebruik hulle weer.",
            "Koppel hulle: verbind uitsette met insette en bou lewendige paneelborde of stroomkettings volgens ReactiveX.",
            "Gebruik data: skripte kan webadresse, lêers en databasisse lees nadat hulle jou toestemming gevra het.",
            "Deel: voer uit na PNG, JPEG, GIF, vektor-PDF of ’n selfstandige webblad. Dokumente is .fcx-lêers.",
            "Tabelle: lees CSV-, Excel-, OpenDocument- en HTML-lêers, kies kolomme, filtreer en voeg hulle saam.",
            "Vra en soek: ’n KI-agent en ’n e-posblok met jou eie rekeninge, plekke wat op ’n kaart gekies word en brandstofpryse met jou eie Google-sleutel. Hierdie dienste kan geld kos.",
            "Begin vinnig: voorbeelde vir die huis en kantoor, van ’n weeklikse gesinspyskaart tot ’n projekplan.",
            "Omskep en doen verslag: maak tabelle van JSON of stel dit saam deur waardes te klik, skryf rekords volgens primêre sleutel in CSV- en TSV-lêers, en druk die tekening of stoor dit as ’n verslag.",
        ],
        "warning": "Skripte is nie afgesonder nie: hulle kan met jou gebruikersregte optree. Maak slegs dokumente oop met skripte wat jy vertrou.",
        "language": "Die toepassing se koppelvlak is in Engels.",
        "features": [
            "Oneindige doek met vorms, ink, Bézier-paaie en teks",
            "Lewendige voorwerpe in TypeScript of JavaScript",
            "Ingeboude koderedigeerder met voltooiing en foutmerke",
            "Insette en uitsette wat voorwerpe koppel",
            "Stroomoperateurs: interval, map, filter, zip, merge, debounce en meer",
            "Grafieke, meters, tabelle, skuiwers en databronne",
            "Herbruikbare voorwerpprototipes met eienskappe en handvatsels",
            "Uitvoer na PNG, JPEG, GIF, vektor-PDF en HTML",
            "Ontdoen en herdoen, bevelsoektog en aanpasbare kortpaaie",
            "Bevelreël en MCP-bediener vir outomatisering",
            "Tabelle uit CSV, Excel, OpenDocument en HTML, met keuse, filter en samevoeging",
            "Kies ’n plek op ’n kaart en gee dit aan ander voorwerpe",
            "KI-agent met jou eie sleutel: by nuwe invoer of volgens skedule, met opsionele websoektog",
            "E-posblok wat die boodskappe lees wat by jou filters pas",
            "Brandstofpryse naby jou, met jou eie Google Places-sleutel",
            "Gereed voorbeelde: gesinspyskaart, naweekidees, begroting, spanbord en meer",
            "JSON-gereedskap: tabelle uit JSON, stel saam en omvou deur waardes te klik",
            "Loopknoppies op voorwerpe, ’n drukknop, en Loop en Stop in die titelbalk",
            "Verslae van die tekening: druk, of stoor as PDF, PNG of Markdown",
            "Voeg rekords by CSV- en TSV-lêers, of werk hulle by volgens primêre sleutel",
        ],
        "captions": ["Tuisskerm: nuwe dokumente, onlangse lêers en voorbeelde", "Stroomoperateurs, ’n drukknop en ’n verslagvoorwerp in ’n lewendige ketting", "’n Paneelbord van lewendige voorwerpe", "’n Vloeidiagram met vorms, teks en handvatsels", "Programmeer ’n voorwerp, met voltooiing van sy eienskappe", "Voeg tabellêers saam, filtreer hulle en merk die primêre sleutel", "Kies ’n plek op die kaart", "Maak van JSON ’n tabel deur die waardes te kies", "Stel een JSON-dokument saam uit verskeie gekoppelde voorwerpe", "Die voorbeeld van ’n maandelikse begroting, met ’n gekoppelde grafiek"],
        "search": ["witbord", "diagram", "oneindige doek", "paneelbord", "datavisualisering", "skets", "skrip"],
    },
    "ar": {
        "short": "لوحة لا نهائية للرسومات والمخططات، يمكن أن تكون عناصرها حيّة ومبرمجة ومتصلة بالبيانات.",
        "intro": "FireCanvas لوحة لا نهائية تنبض فيها الرسومات بالحياة. ارسم بالأشكال والحبر ومسارات بيزيه والنص، ثم أضف عناصر تشغّل برامج نصية: مخططات ومقاييس وجداول ومصادر بيانات ومعاملات تدفق تصل بينها.",
        "body": [
            "الرسم: مستطيلات وأشكال بيضاوية وخطوط ورسم حر ومسارات بيزيه بأداة القلم ونص قابل للتعديل.",
            "العناصر: اكتبها بلغة TypeScript أو JavaScript في المحرر المدمج، وامنحها خصائص ومقابض وأعد استخدامها.",
            "الربط: صل المخارج بالمداخل لبناء لوحات معلومات حيّة أو سلاسل تدفق على نمط ReactiveX.",
            "البيانات: تقرأ البرامج النصية عناوين الويب والملفات وقواعد البيانات بعد طلب إذنك.",
            "المشاركة: صدّر إلى PNG أو JPEG أو GIF أو PDF متجهي أو صفحة ويب مستقلة. المستندات ملفات ‎.fcx.",
            "الجداول: اقرأ ملفات CSV وExcel وOpenDocument وHTML، ثم اختر الأعمدة وصفِّها وادمجها.",
            "الاستعلام: وكيل ذكاء اصطناعي وعنصر للبريد يستخدمان حساباتك، وأماكن تختارها على الخريطة، وأسعار الوقود بمفتاح Google الخاص بك. قد تكون هذه الخدمات مدفوعة.",
            "بداية سريعة: أمثلة للمنزل والمكتب، من قائمة طعام أسبوعية للأسرة إلى جدول مشروع.",
            "التحويل والتقارير: حوّل JSON إلى جداول أو ركّبه بالنقر على القيم، واكتب السجلات في ملفات CSV وTSV حسب المفتاح الأساسي، واطبع الرسم أو احفظه تقريرًا.",
        ],
        "warning": "البرامج النصية غير معزولة: يمكنها العمل بصلاحيات المستخدم. افتح فقط المستندات التي تثق ببرامجها النصية.",
        "language": "واجهة التطبيق باللغة الإنجليزية.",
        "features": [
            "لوحة لا نهائية بالأشكال والحبر ومسارات بيزيه والنص",
            "عناصر حيّة مبرمجة بلغة TypeScript أو JavaScript",
            "محرر شيفرة مدمج مع الإكمال وتعليم الأخطاء",
            "مداخل ومخارج تربط العناصر",
            "معاملات التدفق: interval وmap وfilter وzip وmerge وdebounce وغيرها",
            "مخططات ومقاييس وجداول ومنزلقات ومصادر بيانات",
            "نماذج عناصر قابلة لإعادة الاستخدام بخصائص ومقابض",
            "تصدير إلى PNG وJPEG وGIF وPDF متجهي وHTML",
            "تراجع وإعادة وبحث عن الأوامر واختصارات قابلة للتعديل",
            "سطر أوامر وخادم MCP للأتمتة",
            "جداول من CSV وExcel وOpenDocument وHTML مع الاختيار والتصفية والدمج",
            "اختر موقعًا على الخريطة ومرّره إلى عناصر أخرى",
            "وكيل ذكاء اصطناعي بمفتاحك: عند كل مدخل أو وفق جدول، مع بحث اختياري في الويب",
            "عنصر بريد يقرأ الرسائل المطابقة لمرشحاتك",
            "أسعار الوقود القريبة منك بمفتاح Google Places الخاص بك",
            "أمثلة جاهزة: قائمة طعام الأسرة وأفكار نهاية الأسبوع والميزانية ولوحة الفريق وغيرها",
            "أدوات JSON: جداول من JSON، وتركيبه وتغليفه بالنقر على القيم",
            "أزرار تشغيل على العناصر وزر ضغط، وتشغيل وإيقاف في شريط العنوان",
            "تقارير عن الرسم: اطبعها أو احفظها بصيغة PDF أو PNG أو Markdown",
            "أضف سجلات إلى ملفات CSV وTSV أو حدّثها حسب المفتاح الأساسي",
        ],
        "captions": ["الشاشة الرئيسية: مستندات جديدة وملفات حديثة وأمثلة", "معاملات تدفق وزر ضغط وعنصر تقرير في سلسلة حيّة", "لوحة معلومات من عناصر حيّة", "مخطط انسيابي بأشكال ونص ومقابض", "برمجة عنصر مع إكمال خصائصه", "دمج ملفات الجداول وتصفيتها وتحديد أعمدة المفتاح الأساسي", "اختيار موقع على الخريطة", "تحويل JSON إلى جدول باختيار قيمه", "تركيب مستند JSON واحد من عدة عناصر مربوطة", "مثال الميزانية الشهرية مع مخطط مربوط"],
        "search": ["سبورة بيضاء", "مخطط", "لوحة لا نهائية", "لوحة معلومات", "تصور البيانات", "رسم", "برمجة"],
    },
}


def description(t: dict) -> str:
    parts = [t["intro"], "\n".join(f"• {line}" for line in t["body"]), t["warning"], t["language"]]
    return "\n\n".join(p for p in parts if p)


def values(t: dict) -> dict:
    out = {
        "Title": "FireCanvas",
        "ShortTitle": "FireCanvas",
        "DevStudio": "K3D0",
        "CopyrightTrademarkInformation": "© 2026 alfu32 / K3D0. All rights reserved.",
        "AdditionalLicenseTerms": "Proprietary software. No right to repackage or redistribute.",
        "Description": description(t),
        "ShortDescription": t["short"],
        "MinimumHardwareReq1": "Windows 10 version 1809 (x64)",
        "MinimumHardwareReq2": "Microsoft Edge WebView2 Runtime",
        "OverrideLogosForWin10": "True",
    }
    out.update({f"Feature{i}": v for i, v in enumerate(t["features"], 1)})
    out.update({f"DesktopScreenshotCaption{i}": v for i, v in enumerate(t["captions"], 1)})
    out.update({f"SearchTerm{i}": v for i, v in enumerate(t["search"], 1)})
    return out


def shared() -> dict:
    """Images, in the `default` column: every language uses them."""
    root = FOLDER.name
    out = {f"DesktopScreenshot{i}": f"{root}/screenshots/{name}" for i, name in enumerate(SCREENSHOTS, 1)}
    out.update({field: f"{root}/logos/{name}" for field, name in IMAGES.items()})
    return out


def check(language: str, t: dict) -> None:
    assert len(description(t)) <= 10_000, language
    assert len(t["short"]) <= 270, (language, len(t["short"]))
    assert len(t["features"]) <= 20 and all(len(f) <= 200 for f in t["features"]), language
    assert len(t["captions"]) == len(SCREENSHOTS) and all(len(c) <= 200 for c in t["captions"]), language
    words = sum(len(s.split()) for s in t["search"])
    assert len(t["search"]) <= 7 and words <= 21 and all(len(s) <= 30 for s in t["search"]), language


def main() -> None:
    with open(HERE / "msstore-export.csv", encoding="utf-8-sig", newline="") as f:
        rows = list(csv.reader(f))
    header = rows[0]
    columns = header[header.index("default"):]
    assert set(columns) - {"default"} == set(TEXTS), f"listing languages changed: {columns}"
    filled = {"default": shared(), **{language: values(t) for language, t in TEXTS.items()}}
    for language, t in TEXTS.items():
        check(language, t)
    known = {row[0] for row in rows[1:]}
    for language, cells in filled.items():
        assert set(cells) <= known, (language, set(cells) - known)
    for row in rows[1:]:
        row.extend([""] * (len(header) - len(row)))
        for column in columns:
            if row[0] in filled[column]:
                row[header.index(column)] = filled[column][row[0]]
    for path in shared().values():
        assert (HERE / path).is_file(), f"missing image {path}"
    with open(FOLDER / "listing.csv", "w", encoding="utf-8-sig", newline="") as f:
        csv.writer(f, lineterminator="\r\n").writerows(rows)
    print(f"wrote {FOLDER / 'listing.csv'}: {len(TEXTS)} languages, {len(shared())} images")


if __name__ == "__main__":
    main()
