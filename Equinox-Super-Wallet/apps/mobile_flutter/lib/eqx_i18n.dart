import 'package:flutter/material.dart';

class EqxI18n {
  static final ValueNotifier<String> localeNotifier = ValueNotifier<String>(_detectSystemLang());

  static const Map<String, String> supportedLanguages = {
    'bn': 'বাংলা',
    'hi': 'हिन्दी',
    'en': 'English',
    'es': 'Español',
    'ar': 'العربية',
  };

  static String _detectSystemLang() {
    final code = WidgetsBinding.instance.platformDispatcher.locale.languageCode.toLowerCase();
    return supportedLanguages.containsKey(code) ? code : 'en';
  }

  static bool get isRtl => localeNotifier.value == 'ar';

  static void setLanguage(String code) {
    if (supportedLanguages.containsKey(code)) {
      localeNotifier.value = code;
    }
  }

  static String t(String key) {
    final lang = localeNotifier.value;
    return _strings[lang]?[key] ?? _strings['en']?[key] ?? key;
  }

  static const Map<String, Map<String, String>> _strings = {
    'en': {
      'title': 'Easy Pay & Split',
      'subtitle': 'Payment request preview • Sending unavailable',
      'tab_send': 'Send',
      'tab_link': 'Pay Link',
      'tab_split': 'Split Bill',
      'recipient_hint': 'Enter @name.eqx, phone ID, or 0x address',
      'amount_label': 'Amount',
      'note_hint': 'Note (e.g. Dinner, Rent)',
      'new_recipient_warn': 'Recipient history is unavailable here. Double-check the recipient details.',
      'fee_unavailable': 'Fee estimate unavailable. This preview cannot send funds; no transaction will be submitted.',
      'send_btn': 'Send unavailable — preview only',
      'send_done': 'Preview only. No payment or transaction was submitted.',
      'your_handle': 'Your ID (e.g. rahul@equinox)',
      'gen_link_btn': 'Copy Payment Request Link',
      'link_copied': 'Preview request link copied. No payment was made.',
      'link_preview_notice': 'Preview link only; it does not submit a payment and may not be active.',
      'total_bill': 'Total Bill Amount',
      'people_count': 'Split Between (People)',
      'per_person': 'Each Person Pays',
      'copy_split': 'Copy Split Bill Request',
      'split_copied': 'Split-bill preview copied. No payment was made.',
      'invalid_amt': 'Please enter a valid amount greater than 0',
      'invalid_rec': 'Please enter a valid @handle or address',
      'fab_label': 'Easy Pay',
    },
    'bn': {
      'title': 'সহজ পেমেন্ট ও স্প্লিট বিল',
      'subtitle': 'পেমেন্ট অনুরোধের প্রিভিউ • পাঠানো উপলভ্য নয়',
      'tab_send': 'পাঠান',
      'tab_link': 'পেমেন্ট লিংক',
      'tab_split': 'বিল ভাগ',
      'recipient_hint': '@name.eqx, ফোন আইডি বা 0x অ্যাড্রেস লিখুন',
      'amount_label': 'পরিমাণ',
      'note_hint': 'নোট (যেমন: ডিনার, ভাড়া)',
      'new_recipient_warn': 'এই প্রাপকের ইতিহাস এখানে পাওয়া যায় না। পাঠানোর আগে তথ্য যাচাই করুন।',
      'fee_unavailable': 'ফি অনুমান পাওয়া যায়নি। এই প্রিভিউ থেকে অর্থ পাঠানো যায় না; কোনো লেনদেন জমা হবে না।',
      'send_btn': 'পাঠানো উপলভ্য নয় — শুধু প্রিভিউ',
      'send_done': 'শুধু প্রিভিউ। কোনো পেমেন্ট বা লেনদেন জমা হয়নি।',
      'your_handle': 'আপনার আইডি (যেমন: rahul@equinox)',
      'gen_link_btn': 'পেমেন্ট রিকোয়েস্ট লিংক কপি করুন',
      'link_copied': 'প্রিভিউ অনুরোধের লিংক কপি হয়েছে। পেমেন্ট হয়নি।',
      'link_preview_notice': 'শুধু প্রিভিউ লিংক; এটি পেমেন্ট জমা দেয় না এবং সক্রিয় নাও হতে পারে।',
      'total_bill': 'মোট বিলের পরিমাণ',
      'people_count': 'কতজনের মধ্যে ভাগ হবে',
      'per_person': 'জনপ্রতি দিতে হবে',
      'copy_split': 'স্প্লিট বিল লিংক কপি করুন',
      'split_copied': 'বিল ভাগের প্রিভিউ কপি হয়েছে। পেমেন্ট হয়নি।',
      'invalid_amt': 'দয়া করে ০-এর বেশি সঠিক পরিমাণ লিখুন',
      'invalid_rec': 'দয়া করে সঠিক @handle বা অ্যাড্রেস লিখুন',
      'fab_label': 'সহজ পে',
    },
    'hi': {
      'title': 'आसान पेमेंट और स्प्लिट बिल',
      'subtitle': 'पेमेंट अनुरोध प्रीव्यू • भेजना उपलब्ध नहीं',
      'tab_send': 'भेजें',
      'tab_link': 'पेमेंट लिंक',
      'tab_split': 'बिल बांटें',
      'recipient_hint': '@name.eqx, फोन आईडी या 0x एड्रेस लिखें',
      'amount_label': 'राशि (Amount)',
      'note_hint': 'नोट (जैसे: डिनर, किराया)',
      'new_recipient_warn': 'इस प्राप्तकर्ता का इतिहास यहां उपलब्ध नहीं है। विवरण जांच लें।',
      'fee_unavailable': 'फीस अनुमान उपलब्ध नहीं। इस प्रीव्यू से फंड नहीं भेजे जा सकते; कोई ट्रांजैक्शन सबमिट नहीं होगा।',
      'send_btn': 'भेजना उपलब्ध नहीं — केवल प्रीव्यू',
      'send_done': 'केवल प्रीव्यू। कोई भुगतान या ट्रांजैक्शन सबमिट नहीं हुआ।',
      'your_handle': 'आपकी आईडी (जैसे: rahul@equinox)',
      'gen_link_btn': 'पेमेंट रिक्वेस्ट लिंक कॉपी करें',
      'link_copied': 'प्रीव्यू अनुरोध लिंक कॉपी हुआ। भुगतान नहीं हुआ।',
      'link_preview_notice': 'केवल प्रीव्यू लिंक; यह भुगतान सबमिट नहीं करता और सक्रिय न भी हो सकता है।',
      'total_bill': 'कुल बिल राशि',
      'people_count': 'कितने लोगों में बांटना है',
      'per_person': 'प्रति व्यक्ति राशि',
      'copy_split': 'स्प्लिट बिल लिंक कॉपी करें',
      'split_copied': 'बिल-विभाजन प्रीव्यू कॉपी हुआ। भुगतान नहीं हुआ।',
      'invalid_amt': 'कृपया 0 से अधिक सही राशि दर्ज करें',
      'invalid_rec': 'कृपया सही @handle या एड्रेस दर्ज करें',
      'fab_label': 'आसान पे',
    },
    'es': {
      'title': 'Pago Fácil y Dividir',
      'subtitle': 'Vista previa de solicitud • Envío no disponible',
      'tab_send': 'Enviar',
      'tab_link': 'Enlace',
      'tab_split': 'Dividir',
      'recipient_hint': 'Ingresa @name.eqx o dirección 0x',
      'amount_label': 'Monto',
      'note_hint': 'Nota (ej. Cena)',
      'new_recipient_warn': 'El historial del destinatario no está disponible aquí. Verifica los datos.',
      'fee_unavailable': 'Estimación de tarifa no disponible. Esta vista previa no puede enviar fondos ni enviar una transacción.',
      'send_btn': 'Envío no disponible — solo vista previa',
      'send_done': 'Solo vista previa. No se envió ningún pago ni transacción.',
      'your_handle': 'Tu ID (ej. rahul@equinox)',
      'gen_link_btn': 'Copiar Enlace de Pago',
      'link_copied': 'Enlace de solicitud de vista previa copiado. No se realizó ningún pago.',
      'link_preview_notice': 'Solo enlace de vista previa; no envía pagos y puede no estar activo.',
      'total_bill': 'Total de la Cuenta',
      'people_count': 'Personas',
      'per_person': 'Cada Persona Paga',
      'copy_split': 'Copiar Solicitud Dividida',
      'split_copied': 'Vista previa de división copiada. No se realizó ningún pago.',
      'invalid_amt': 'Ingresa un monto válido mayor a 0',
      'invalid_rec': 'Ingresa un @handle o dirección válida',
      'fab_label': 'Pagar',
    },
    'ar': {
      'title': 'الدفع السهل وتقسيم الفاتورة',
      'subtitle': 'معاينة طلب دفع • الإرسال غير متاح',
      'tab_send': 'إرسال',
      'tab_link': 'رابط دفع',
      'tab_split': 'تقسيم',
      'recipient_hint': 'أدخل @name.eqx أو عنوان 0x',
      'amount_label': 'المبلغ',
      'note_hint': 'ملاحظة (مثل: عشاء)',
      'new_recipient_warn': 'سجل المستلم غير متاح هنا. يرجى التحقق من التفاصيل.',
      'fee_unavailable': 'تقدير الرسوم غير متاح. لا يمكن لهذه المعاينة إرسال الأموال أو تقديم معاملة.',
      'send_btn': 'الإرسال غير متاح — معاينة فقط',
      'send_done': 'معاينة فقط. لم يتم تقديم أي دفع أو معاملة.',
      'your_handle': 'معرّفك (مثل: rahul@equinox)',
      'gen_link_btn': 'نسخ رابط طلب الدفع',
      'link_copied': 'تم نسخ رابط طلب المعاينة. لم يتم الدفع.',
      'link_preview_notice': 'رابط معاينة فقط؛ لا يرسل دفعة وقد لا يكون نشطاً.',
      'total_bill': 'إجمالي الفاتورة',
      'people_count': 'عدد الأشخاص',
      'per_person': 'حصة كل شخص',
      'copy_split': 'نسخ طلب تقسيم الفاتورة',
      'split_copied': 'تم نسخ معاينة تقسيم الفاتورة. لم يتم الدفع.',
      'invalid_amt': 'أدخل مبلغاً صحيحاً أكبر من 0',
      'invalid_rec': 'أدخل معرّفاً أو عنواناً صحيحاً',
      'fab_label': 'دفع سهل',
    },
  };
}