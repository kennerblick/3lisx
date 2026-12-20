//! Settings that can be missing in the result without opening anything. Everything that is
//! not here is unknown, and then it is left out with all that depends on it.

use crate::{
    Level::{self, Differs, LeftOut, NotNeeded},
    directive::Directive,
    note::{KEY_EXCHANGE, Notes},
    route::COMPRESSION,
};

pub const UNKNOWN: &str = "3lisx has nothing that corresponds to it";

/// A level, a message, and the names separated by spaces.
type Group = (Level, &'static str, &'static str);

const GROUPS: &[Group] = &[
    (
        NotNeeded,
        "3lisx decides this itself",
        "acceptfilter acceptpathinfo addalt addaltbyencoding addaltbytype adddefaultcharset \
         adddescription addicon addiconbyencoding addiconbytype allowencodedslashes \
         asyncrequestworkerfactor browsermatch browsermatchnocase buffersize cacheroot \
         cachedirlength cachedirlevels chrootdir coredumpdirectory defaulticon \
         defaultruntimedir directorycheckhandler directoryindexredirect directoryslash \
         enableexceptionhook enablemmap enablesendfile fileetag flushmaxpipelined \
         flushmaxthreshold gracefulshutdowntimeout group h2direct h2earlyhints \
         h2maxsessionstreams h2maxworkeridleseconds h2maxworkers h2minworkers h2moderntlsonly \
         h2outputbuffering h2padding h2serializeheaders h2streammaxmemsize h2tlscooldownsize \
         h2tlswarmupsize h2upgrade h2windowsize headername hostnamelookups \
         httpprotocoloptions identitycheck indexignore indexignorereset indexoptions \
         indexorderdefault indexstylesheet keepalive limitinternalrecursion \
         limitrequestfields limitrequestfieldsize limitrequestline listenbacklog \
         listencoresbucketsratio loadfile maxclients maxconnectionsperchild \
         maxkeepaliverequests maxmemfree maxranges maxrequestsperchild maxrequestworkers \
         maxspareservers maxsparethreads minspareservers minsparethreads mutex \
         namevirtualhost passenv pidfile protocol protocols protocolshonororder qualifyredirecturl \
         readmename receivebuffersize regexdefaultoptions registerhttpmethod scoreboardfile \
         sendbuffersize serverlimit seterrorslevel setenv setenvif setenvifnocase setregexpoptions \
         startservers startthreads strictrequireport threadlimit threadsperchild \
         threadstacksize traceenable unsetenv usecanonicalphysicalport user \
         watchdoginterval",
    ),
    (
        Differs,
        "the time limits of 3lisx are fixed, see docs/ARCHITECTURE.md#limits",
        "keepalivetimeout requestreadtimeout timeout",
    ),
    (
        Differs,
        "3lisx writes its log as JSON to its standard output",
        "bufferedlogs customlog dumpioinput dumpiooutput errorlog errorlogformat forensiclog \
         globallog logformat logiotrackttfb loglevel logmessage transferlog \
         h2accesslog",
    ),
    (
        Differs,
        "3lisx sends its own short error pages",
        "errordocument proxyerroroverride serveradmin serversignature servertokens",
    ),
    (
        Differs,
        COMPRESSION,
        "addoutputfilterbytype brotlialteretag brotlicompressionlevel \
         brotlicompressionmaxinputblock brotlicompressionquality brotlicompressionwindow \
         brotlifilternote brotliwindow deflatealteretag deflatebuffersize \
         deflatecompressionlevel deflatefilternote deflateinflatelimitrequestbody \
         deflateinflateratioburst deflateinflateratiolimit deflatememlevel deflatewindowsize \
         filterchain filterdeclare filterprotocol filterprovider filtertrace",
    ),
    (
        Differs,
        "browsers are not told how long they may keep files",
        "expiresactive expiresbytype expiresdefault",
    ),
    (
        Differs,
        "nothing is cached",
        "cachedefaultexpire cachedetailheader cachedisable cacheenable cacheheader \
         cacheignorecachecontrol cacheignoreheaders cacheignorenolastmod \
         cacheignorequerystring cacheignoreurlsessionidentifiers cachekeybaseurl \
         cachelastmodifiedfactor cachelock cachelockmaxage cachelockpath cachemaxexpire \
         cachemaxfilesize cacheminexpire cacheminfilesize cachequickhandler cachereadsize \
         cachereadtime cachesocache cachesocachemaxsize cachesocachemaxtime \
         cachesocachemintime cachesocachereadsize cachesocachereadtime \
         cachestaleonerror cachestoreexpired cachestorenostore cachestoreprivate",
    ),
    (
        Differs,
        "the type only depends on the last ending of a file, and there is one file for all \
         languages",
        "addcharset addencoding addlanguage charsetdefault charsetoptions charsetsourceenc \
         cachenegotiateddocs defaultlanguage defaulttype forcelanguagepriority \
         languagepriority mimemagicfile modmimeusepathinfo removecharset removeencoding \
         removehandler removelanguage removeoutputfilter removetype typesconfig",
    ),
    (
        Differs,
        "3lisx only uses strong algorithms, see tls_profile",
        "sslciphersuite sslhonorcipherorder sslopensslconfcmd sslprotocol \
         sslsecurityleveloverride",
    ),
    (Differs, KEY_EXCHANGE, "ssleccurve"),
    (
        NotNeeded,
        "3lisx decides itself how it stores and checks certificates and sessions",
        "mdactivationdelay mdbaseserver mdcachallenges mdcertificatecheck mdcertificatemonitor \
         mdcertificateprotocol mdcertificatestatus mdchallengedns01 mdchallengedns01version \
         mdcheckinterval mdcontactemail mdexternalaccountbinding mddrivemode \
         mdhttpproxy mdinitialdelay mdmatchnames mdmember mdmembers mdmessagecmd mdmuststaple \
         mdnotifycmd mdportmap mdprivatekeys mdprofile mdprofilemandatory mdrenewmode \
         mdrenewviaari mdrenewwindow mdretrydelay mdretryfailover mdserverstatus mdstapleothers \
         mdstapling mdstaplingkeepresponse mdstaplingrenewwindow mdstoredir mdstorelocks \
         mdwarnwindow sslcryptodevice sslocspenable sslpassphrasedialog sslpolicy \
         sslrandomseed sslrenegbuffersize sslsessioncache sslsessioncachetimeout \
         sslsessionticketkeyfile sslsessiontickets sslstaplingcache \
         sslstaplingerrorcachetimeout sslstaplingfaketrylater sslstaplingforceurl \
         sslstaplingrespondertimeout sslstaplingresponsemaxage sslstaplingresponsetimeskew \
         sslstaplingreturnrespondererrors sslstaplingstandardcachetimeout sslusestapling",
    ),
    (
        Differs,
        "connections without a known name are refused",
        "sslstrictsnivhostcheck sslvhostsnipolicy",
    ),
    (
        Differs,
        "visitors of HTTP only get a redirect if the site for HTTP has one",
        "mdrequirehttps",
    ),
    (
        NotNeeded,
        "only counts together with SSLVerifyClient, and then the site is commented out",
        "sslcacertificatefile sslcacertificatepath sslcadnrequestfile sslcadnrequestpath \
         sslcarevocationcheck sslcarevocationfile sslcarevocationpath ssloptions \
         sslusername sslverifydepth",
    ),
    (
        Differs,
        "certificates of backends are always verified with the authorities of the system, and \
         backends get none",
        "sslproxycacertificatefile sslproxycacertificatepath sslproxycarevocationcheck \
         sslproxycarevocationfile sslproxycarevocationpath sslproxycheckpeercn \
         sslproxycheckpeerexpire sslproxycheckpeername sslproxyciphersuite sslproxyengine \
         sslproxymachinecertificatechainfile sslproxymachinecertificatefile \
         sslproxymachinecertificatepath sslproxyprotocol sslproxyverify sslproxyverifydepth",
    ),
    (
        Differs,
        "servers are used in turn, and a failed one is skipped for 10 seconds",
        "balancergrowth balancerinherit balancerpersist proxyhcexpr proxyhctemplate \
         proxyhctpsize proxyset",
    ),
    (
        Differs,
        "responses of backends reach the visitors as they are, also addresses in them",
        "proxypassreverse proxypassreversecookiedomain proxypassreversecookiepath",
    ),
    (
        NotNeeded,
        "3lisx decides itself how it speaks with backends",
        "proxybadheader proxybuffersize proxydomain proxyiobuffersize proxymaxforwards \
         proxyreceivebuffersize proxystatus proxytimeout proxyvia \
         proxywebsocketfallbacktoproxyhttp noproxy proxysourceaddress proxyaddheaders \
         proxyfcgibackendtype proxyfcgisetenvif allowconnect",
    ),
    (
        Differs,
        "3lisx only knows the address of the connection, so behind another proxy the log, the \
         limits and X-Forwarded-For contain the address of that proxy",
        "remoteipheader remoteipinternalproxy remoteipinternalproxylist remoteipproxiesheader \
         remoteipproxyprotocol remoteipproxyprotocolexceptions remoteiptrustedproxy \
         remoteiptrustedproxylist",
    ),
    (
        NotNeeded,
        "only counts together with Require, and then 3lisx leaves out what this protects",
        "anonymous anonymous_logemail anonymous_mustgiveemail anonymous_nouserid \
         anonymous_verifyemail authbasicauthoritative authbasicprovider authbasicusedigestalgorithm \
         authdbduserpwquery authdbduserrealmquery authdbmgroupfile authdbmtype \
         authdbmuserfile authdigestalgorithm authdigestdomain authdigestnoncelifetime \
         authdigestprovider authdigestqop authdigestshmemsize authgroupfile \
         authldapbinddn authldapbindpassword authldapcharsetconfig authldapgroupattribute \
         authldapgroupattributeisdn authldapremoteuserattribute authldapremoteuserisdn \
         authldapurl authname <authnprovideralias> authtype authuserfile authzsendforbiddenonfailure \
         <authzprovideralias> ldapcacheentries ldapcachettl ldapconnectionpoolttl \
         ldapconnectiontimeout ldaplibrarydebug ldapopcacheentries ldapopcachettl \
         ldapreferralhoplimit ldapreferrals ldapretries ldapretrydelay ldapsharedcachefile \
         ldapsharedcachesize ldaptimeout ldaptrustedclientcert ldaptrustedglobalcert \
         ldaptrustedmode ldapverifyservercert",
    ),
    (
        NotNeeded,
        "3lisx does not run programs, and what needs one is left out",
        "php_admin_flag php_admin_value php_flag php_value phpinidir scriptlog scriptlogbuffer \
         scriptloglength scriptsock cgidscripttimeout cgipassauth cgivar suexec \
         suexecusergroup ssiendtag ssierrormsg ssietag ssilastmodified ssilegacyexprparser \
         ssistarttag ssitimeformat ssiundefinedecho xbithack wsgiapplicationgroup \
         wsgidaemonprocess wsgipassauthorization wsgiprocessgroup wsgipythonhome \
         wsgipythonpath wsgirestrictembedded wsgisocketprefix",
    ),
    (
        NotNeeded,
        "only counts where a rule uses it, and every rule has its own note",
        "rewritebase rewritecond rewriteengine rewritemap",
    ),
    (
        Differs,
        "there is no page about the state of the server, see docs/ARCHITECTURE.md",
        "extendedstatus seerequesttail",
    ),
    (
        LeftOut,
        "3lisx does not forward requests to servers that visitors choose",
        "proxyblock proxyremote proxyremotematch proxyrequests",
    ),
];

/// Adds a note about a setting, or returns that it is unknown.
pub fn explain(notes: &mut Notes, line: &Directive) -> Result<(), &'static str> {
    let contains = |names: &str| names.split_whitespace().any(|known| known == line.name);
    let mut groups = GROUPS.iter();
    let group = groups.find(|(_, _, names)| contains(names));
    let (level, message, _) = group.ok_or(UNKNOWN)?;
    notes.add_for_all(*level, line, message);
    Ok(())
}
