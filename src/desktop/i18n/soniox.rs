//! The Soniox API key: General's row, its sheet, and the first run's page.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Language: {}", ["Język: {}", "语言：{}", "言語: {}", "Sprache: {}", "Idioma: {}", "Мова: {}"]),
    ("Hex can't listen until you add your Soniox API key", ["Hex nie może słuchać, dopóki nie dodasz klucza API Soniox", "添加 Soniox API 密钥后，Hex 才能听写", "Soniox の API キーを追加するまで、Hex は聞き取れません", "Hex kann erst zuhören, wenn du deinen Soniox-API-Schlüssel hinzufügst", "Hex no puede escuchar hasta que añadas tu clave de API de Soniox", "Hex не може слухати, доки ви не додасте ключ API Soniox"]),
    ("That doesn't look like an API key", ["To nie wygląda na klucz API", "这看起来不像 API 密钥", "API キーではないようです", "Das sieht nicht nach einem API-Schlüssel aus", "Eso no parece una clave de API", "Це не схоже на ключ API"]),
    ("Couldn't save the key", ["Nie udało się zapisać klucza", "无法保存密钥", "キーを保存できませんでした", "Der Schlüssel konnte nicht gesichert werden", "No se pudo guardar la clave", "Не вдалося зберегти ключ"]),
    ("Hex sends what you say to Soniox to turn it into text", ["Hex wysyła to, co mówisz, do Soniox, aby zamienić to na tekst", "Hex 会把你说的话发送给 Soniox 转成文字", "Hex は話した内容を Soniox に送信してテキストに変換します", "Hex sendet das Gesagte an Soniox, um es in Text umzuwandeln", "Hex envía lo que dices a Soniox para convertirlo en texto", "Hex надсилає сказане до Soniox, щоб перетворити його на текст"]),
    ("Soniox API key", ["Klucz API Soniox", "Soniox API 密钥", "Soniox API キー", "Soniox-API-Schlüssel", "Clave de API de Soniox", "Ключ API Soniox"]),
    ("Paste your Soniox API key", ["Wklej swój klucz API Soniox", "粘贴你的 Soniox API 密钥", "Soniox API キーを貼り付け", "Füge deinen Soniox-API-Schlüssel ein", "Pega tu clave de API de Soniox", "Вставте свій ключ API Soniox"]),
    ("Hex keeps the key in your Mac's Keychain.", ["Hex przechowuje klucz w pęku kluczy na Twoim Macu.", "Hex 将密钥保存在 Mac 的钥匙串中。", "Hex はキーを Mac のキーチェーンに保存します。", "Hex bewahrt den Schlüssel im Schlüsselbund deines Mac auf.", "Hex guarda la clave en el llavero de tu Mac.", "Hex зберігає ключ у В’язці на вашому Mac."]),
    ("Get a key", ["Uzyskaj klucz", "获取密钥", "キーを取得", "Schlüssel holen", "Obtener una clave", "Отримати ключ"]),
    ("Set up later", ["Skonfiguruj później", "稍后设置", "後で設定", "Später einrichten", "Configurar más tarde", "Налаштувати пізніше"]),
    ("Connect Soniox", ["Połącz Soniox", "连接 Soniox", "Soniox に接続", "Soniox verbinden", "Conectar Soniox", "Під’єднати Soniox"]),
    ("Audio goes to Soniox until you connect a provider and turn it on.", ["Dźwięk trafia do Soniox, dopóki nie połączysz dostawcy i go nie włączysz.", "在你连接并开启其他提供商之前，音频会发送到 Soniox。", "プロバイダを接続してオンにするまで、音声は Soniox に送信されます。", "Audio geht an Soniox, bis du einen Anbieter verbindest und einschaltest.", "El audio va a Soniox hasta que conectes un proveedor y lo actives.", "Аудіо надходить до Soniox, доки ви не під’єднаєте провайдера й не ввімкнете його."]),
    ("Meetings, files, and the local API always use Soniox.", ["Spotkania, pliki i lokalne API zawsze używają Soniox.", "会议、文件和本地 API 始终使用 Soniox。", "ミーティング、ファイル、ローカル API は常に Soniox を使います。", "Meetings, Dateien und die lokale API nutzen immer Soniox.", "Las reuniones, los archivos y la API local siempre usan Soniox.", "Зустрічі, файли та локальний API завжди використовують Soniox."]),
    ("Use this remote model for dictation. Turn off to use Soniox.", ["Używaj tego zdalnego modelu do dyktowania. Wyłącz, aby używać Soniox.", "使用此远程模型进行听写。关闭后使用 Soniox。", "音声入力にこのリモートモデルを使います。オフにすると Soniox を使います。", "Dieses entfernte Modell zum Diktieren verwenden. Ausschalten, um Soniox zu verwenden.", "Usa este modelo remoto para dictar. Desactívalo para usar Soniox.", "Використовувати цю віддалену модель для диктування. Вимкніть, щоб використовувати Soniox."]),
    ("Use this remote model for Annotate voice notes. Turn off to use Soniox.", ["Używaj tego zdalnego modelu do notatek głosowych Annotate. Wyłącz, aby używać Soniox.", "使用此远程模型处理 Annotate 语音笔记。关闭后使用 Soniox。", "Annotate の音声メモにこのリモートモデルを使います。オフにすると Soniox を使います。", "Dieses entfernte Modell für Annotate-Sprachnotizen verwenden. Ausschalten, um Soniox zu verwenden.", "Usa este modelo remoto para las notas de voz de Annotate. Desactívalo para usar Soniox.", "Використовувати цю віддалену модель для голосових нотаток Annotate. Вимкніть, щоб використовувати Soniox."]),
    ("Remote dictations finish as one clip; live words and Stop phrase need Soniox", ["Zdalne dyktowanie kończy się jako jeden klip; słowa na żywo i fraza stopu wymagają Soniox", "远程听写会作为一整段完成；实时文字和停止短语需要 Soniox", "リモート音声入力は一つのクリップとして完了します。ライブ表示と停止フレーズには Soniox が必要です", "Entfernte Diktate werden als ein Clip fertig; Live-Wörter und Stopp-Phrase brauchen Soniox", "Los dictados remotos terminan como un solo clip; las palabras en vivo y la frase de parada necesitan Soniox", "Віддалене диктування завершується одним записом; слова наживо та фраза зупинки потребують Soniox"]),
    ("Keep the audio of your dictations in History, so you can turn them into text again", ["Zachowuj dźwięk dyktowania w Historii, aby móc ponownie zamienić go na tekst", "在历史记录中保留听写音频，以便再次转成文字", "音声入力の音声を履歴に残し、もう一度テキストに変換できるようにします", "Das Audio deiner Diktate im Verlauf behalten, damit du sie erneut in Text umwandeln kannst", "Conserva el audio de tus dictados en el Historial para poder convertirlos en texto de nuevo", "Зберігати аудіо диктувань в Історії, щоб можна було знову перетворити їх на текст"]),
];

#[rustfmt::skip]
pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Language: {}", "Langue : {}"),
    ("Hex can't listen until you add your Soniox API key", "Hex ne peut pas écouter tant que vous n'avez pas ajouté votre clé API Soniox"),
    ("That doesn't look like an API key", "Cela ne ressemble pas à une clé API"),
    ("Couldn't save the key", "Impossible d'enregistrer la clé"),
    ("Hex sends what you say to Soniox to turn it into text", "Hex envoie ce que vous dites à Soniox pour le convertir en texte"),
    ("Soniox API key", "Clé API Soniox"),
    ("Paste your Soniox API key", "Collez votre clé API Soniox"),
    ("Hex keeps the key in your Mac's Keychain.", "Hex conserve la clé dans le trousseau de votre Mac."),
    ("Get a key", "Obtenir une clé"),
    ("Set up later", "Configurer plus tard"),
    ("Connect Soniox", "Connecter Soniox"),
    ("Audio goes to Soniox until you connect a provider and turn it on.", "L'audio est envoyé à Soniox tant que vous n'avez pas connecté et activé un fournisseur."),
    ("Meetings, files, and the local API always use Soniox.", "Les réunions, les fichiers et l'API locale utilisent toujours Soniox."),
    ("Use this remote model for dictation. Turn off to use Soniox.", "Utiliser ce modèle distant pour la dictée. Désactivez pour utiliser Soniox."),
    ("Use this remote model for Annotate voice notes. Turn off to use Soniox.", "Utiliser ce modèle distant pour les notes vocales Annotate. Désactivez pour utiliser Soniox."),
    ("Remote dictations finish as one clip; live words and Stop phrase need Soniox", "Les dictées distantes se terminent en un seul extrait ; les mots en direct et la phrase d'arrêt nécessitent Soniox"),
    ("Keep the audio of your dictations in History, so you can turn them into text again", "Conserver l'audio de vos dictées dans l'Historique, pour pouvoir les convertir à nouveau en texte"),
];

#[rustfmt::skip]
pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Language: {}", "Idioma: {}"),
    ("Hex can't listen until you add your Soniox API key", "O Hex não pode ouvir até você adicionar sua chave de API da Soniox"),
    ("That doesn't look like an API key", "Isso não parece uma chave de API"),
    ("Couldn't save the key", "Não foi possível salvar a chave"),
    ("Hex sends what you say to Soniox to turn it into text", "O Hex envia o que você diz à Soniox para transformar em texto"),
    ("Soniox API key", "Chave de API da Soniox"),
    ("Paste your Soniox API key", "Cole sua chave de API da Soniox"),
    ("Hex keeps the key in your Mac's Keychain.", "O Hex guarda a chave nas Chaves do seu Mac."),
    ("Get a key", "Obter uma chave"),
    ("Set up later", "Configurar depois"),
    ("Connect Soniox", "Conectar a Soniox"),
    ("Audio goes to Soniox until you connect a provider and turn it on.", "O áudio vai para a Soniox até você conectar um provedor e ativá-lo."),
    ("Meetings, files, and the local API always use Soniox.", "Reuniões, arquivos e a API local sempre usam a Soniox."),
    ("Use this remote model for dictation. Turn off to use Soniox.", "Use este modelo remoto para ditado. Desative para usar a Soniox."),
    ("Use this remote model for Annotate voice notes. Turn off to use Soniox.", "Use este modelo remoto para notas de voz do Annotate. Desative para usar a Soniox."),
    ("Remote dictations finish as one clip; live words and Stop phrase need Soniox", "Ditados remotos terminam como um único clipe; palavras ao vivo e a frase de parada precisam da Soniox"),
    ("Keep the audio of your dictations in History, so you can turn them into text again", "Mantenha o áudio dos seus ditados no Histórico, para poder transformá-los em texto novamente"),
];

#[rustfmt::skip]
pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Language: {}", "Язык: {}"),
    ("Hex can't listen until you add your Soniox API key", "Hex не может слушать, пока вы не добавите ключ API Soniox"),
    ("That doesn't look like an API key", "Это не похоже на ключ API"),
    ("Couldn't save the key", "Не удалось сохранить ключ"),
    ("Hex sends what you say to Soniox to turn it into text", "Hex отправляет сказанное в Soniox, чтобы превратить его в текст"),
    ("Soniox API key", "Ключ API Soniox"),
    ("Paste your Soniox API key", "Вставьте свой ключ API Soniox"),
    ("Hex keeps the key in your Mac's Keychain.", "Hex хранит ключ в Связке ключей на вашем Mac."),
    ("Get a key", "Получить ключ"),
    ("Set up later", "Настроить позже"),
    ("Connect Soniox", "Подключить Soniox"),
    ("Audio goes to Soniox until you connect a provider and turn it on.", "Аудио отправляется в Soniox, пока вы не подключите провайдера и не включите его."),
    ("Meetings, files, and the local API always use Soniox.", "Встречи, файлы и локальный API всегда используют Soniox."),
    ("Use this remote model for dictation. Turn off to use Soniox.", "Использовать эту удалённую модель для диктовки. Выключите, чтобы использовать Soniox."),
    ("Use this remote model for Annotate voice notes. Turn off to use Soniox.", "Использовать эту удалённую модель для голосовых заметок Annotate. Выключите, чтобы использовать Soniox."),
    ("Remote dictations finish as one clip; live words and Stop phrase need Soniox", "Удалённая диктовка завершается одной записью; слова в реальном времени и стоп-фраза требуют Soniox"),
    ("Keep the audio of your dictations in History, so you can turn them into text again", "Хранить аудио диктовок в Истории, чтобы можно было снова превратить их в текст"),
];

#[rustfmt::skip]
pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Language: {}", "Nyelv: {}"),
    ("Hex can't listen until you add your Soniox API key", "A Hex addig nem tud figyelni, amíg hozzá nem adja a Soniox API-kulcsát"),
    ("That doesn't look like an API key", "Ez nem tűnik API-kulcsnak"),
    ("Couldn't save the key", "Nem sikerült menteni a kulcsot"),
    ("Hex sends what you say to Soniox to turn it into text", "A Hex elküldi a Sonioxnak, amit mond, hogy szöveggé alakítsa"),
    ("Soniox API key", "Soniox API-kulcs"),
    ("Paste your Soniox API key", "Illessze be a Soniox API-kulcsát"),
    ("Hex keeps the key in your Mac's Keychain.", "A Hex a kulcsot a Mac kulcskarikáján tárolja."),
    ("Get a key", "Kulcs beszerzése"),
    ("Set up later", "Beállítás később"),
    ("Connect Soniox", "Soniox csatlakoztatása"),
    ("Audio goes to Soniox until you connect a provider and turn it on.", "A hang a Sonioxhoz kerül, amíg nem csatlakoztat és kapcsol be egy szolgáltatót."),
    ("Meetings, files, and the local API always use Soniox.", "Az értekezletek, a fájlok és a helyi API mindig a Sonioxot használják."),
    ("Use this remote model for dictation. Turn off to use Soniox.", "Ennek a távoli modellnek a használata diktáláshoz. Kapcsolja ki a Soniox használatához."),
    ("Use this remote model for Annotate voice notes. Turn off to use Soniox.", "Ennek a távoli modellnek a használata Annotate hangjegyzetekhez. Kapcsolja ki a Soniox használatához."),
    ("Remote dictations finish as one clip; live words and Stop phrase need Soniox", "A távoli diktálások egyetlen felvételként fejeződnek be; az élő szavakhoz és a leállító kifejezéshez Soniox kell"),
    ("Keep the audio of your dictations in History, so you can turn them into text again", "A diktálások hangjának megőrzése az Előzményekben, hogy újra szöveggé alakíthassa őket"),
];

#[rustfmt::skip]
pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Language: {}", "Dil: {}"),
    ("Hex can't listen until you add your Soniox API key", "Soniox API anahtarınızı ekleyene kadar Hex dinleyemez"),
    ("That doesn't look like an API key", "Bu bir API anahtarına benzemiyor"),
    ("Couldn't save the key", "Anahtar kaydedilemedi"),
    ("Hex sends what you say to Soniox to turn it into text", "Hex, söylediklerinizi metne dönüştürmek için Soniox'a gönderir"),
    ("Soniox API key", "Soniox API anahtarı"),
    ("Paste your Soniox API key", "Soniox API anahtarınızı yapıştırın"),
    ("Hex keeps the key in your Mac's Keychain.", "Hex, anahtarı Mac'inizin Anahtar Zinciri'nde saklar."),
    ("Get a key", "Anahtar al"),
    ("Set up later", "Daha sonra ayarla"),
    ("Connect Soniox", "Soniox'u bağla"),
    ("Audio goes to Soniox until you connect a provider and turn it on.", "Bir sağlayıcı bağlayıp açana kadar ses Soniox'a gider."),
    ("Meetings, files, and the local API always use Soniox.", "Toplantılar, dosyalar ve yerel API her zaman Soniox kullanır."),
    ("Use this remote model for dictation. Turn off to use Soniox.", "Dikte için bu uzak modeli kullan. Soniox kullanmak için kapatın."),
    ("Use this remote model for Annotate voice notes. Turn off to use Soniox.", "Annotate sesli notları için bu uzak modeli kullan. Soniox kullanmak için kapatın."),
    ("Remote dictations finish as one clip; live words and Stop phrase need Soniox", "Uzak dikteler tek bir klip olarak biter; canlı sözcükler ve durdurma ifadesi için Soniox gerekir"),
    ("Keep the audio of your dictations in History, so you can turn them into text again", "Diktelerinizin sesini Geçmiş'te tutun, böylece onları yeniden metne dönüştürebilirsiniz"),
];

#[rustfmt::skip]
pub(super) const ITALIAN: &[(&str, &str)] = &[
    ("Language: {}", "Lingua: {}"),
    ("Hex can't listen until you add your Soniox API key", "Hex non può ascoltare finché non aggiungi la tua chiave API Soniox"),
    ("That doesn't look like an API key", "Non sembra una chiave API"),
    ("Couldn't save the key", "Impossibile salvare la chiave"),
    ("Hex sends what you say to Soniox to turn it into text", "Hex invia ciò che dici a Soniox per trasformarlo in testo"),
    ("Soniox API key", "Chiave API Soniox"),
    ("Paste your Soniox API key", "Incolla la tua chiave API Soniox"),
    ("Hex keeps the key in your Mac's Keychain.", "Hex conserva la chiave nel Portachiavi del tuo Mac."),
    ("Get a key", "Ottieni una chiave"),
    ("Set up later", "Configura più tardi"),
    ("Connect Soniox", "Collega Soniox"),
    ("Audio goes to Soniox until you connect a provider and turn it on.", "L'audio va a Soniox finché non colleghi un fornitore e lo attivi."),
    ("Meetings, files, and the local API always use Soniox.", "Riunioni, file e API locale usano sempre Soniox."),
    ("Use this remote model for dictation. Turn off to use Soniox.", "Usa questo modello remoto per la dettatura. Disattiva per usare Soniox."),
    ("Use this remote model for Annotate voice notes. Turn off to use Soniox.", "Usa questo modello remoto per le note vocali di Annotate. Disattiva per usare Soniox."),
    ("Remote dictations finish as one clip; live words and Stop phrase need Soniox", "Le dettature remote finiscono come un'unica clip; le parole in diretta e la frase di stop richiedono Soniox"),
    ("Keep the audio of your dictations in History, so you can turn them into text again", "Conserva l'audio delle tue dettature nella Cronologia, per poterle trasformare di nuovo in testo"),
];

#[rustfmt::skip]
pub(super) const DUTCH: &[(&str, &str)] = &[
    ("Language: {}", "Taal: {}"),
    ("Hex can't listen until you add your Soniox API key", "Hex kan pas luisteren als je je Soniox-API-sleutel toevoegt"),
    ("That doesn't look like an API key", "Dat lijkt niet op een API-sleutel"),
    ("Couldn't save the key", "Kon de sleutel niet bewaren"),
    ("Hex sends what you say to Soniox to turn it into text", "Hex stuurt wat je zegt naar Soniox om er tekst van te maken"),
    ("Soniox API key", "Soniox-API-sleutel"),
    ("Paste your Soniox API key", "Plak je Soniox-API-sleutel"),
    ("Hex keeps the key in your Mac's Keychain.", "Hex bewaart de sleutel in de sleutelhanger van je Mac."),
    ("Get a key", "Sleutel ophalen"),
    ("Set up later", "Later instellen"),
    ("Connect Soniox", "Soniox verbinden"),
    ("Audio goes to Soniox until you connect a provider and turn it on.", "Audio gaat naar Soniox totdat je een aanbieder verbindt en inschakelt."),
    ("Meetings, files, and the local API always use Soniox.", "Vergaderingen, bestanden en de lokale API gebruiken altijd Soniox."),
    ("Use this remote model for dictation. Turn off to use Soniox.", "Gebruik dit externe model voor dicteren. Schakel uit om Soniox te gebruiken."),
    ("Use this remote model for Annotate voice notes. Turn off to use Soniox.", "Gebruik dit externe model voor Annotate-spraaknotities. Schakel uit om Soniox te gebruiken."),
    ("Remote dictations finish as one clip; live words and Stop phrase need Soniox", "Externe dictaten eindigen als één clip; live woorden en de stopzin hebben Soniox nodig"),
    ("Keep the audio of your dictations in History, so you can turn them into text again", "Bewaar de audio van je dictaten in Geschiedenis, zodat je ze opnieuw in tekst kunt omzetten"),
];
