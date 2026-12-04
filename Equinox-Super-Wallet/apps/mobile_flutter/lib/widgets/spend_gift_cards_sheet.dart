import 'package:flutter/material.dart';
import 'package:url_launcher/url_launcher.dart';

class SpendGiftCardsSheet extends StatefulWidget {
  const SpendGiftCardsSheet({super.key});

  @override
  State<SpendGiftCardsSheet> createState() => _SpendGiftCardsSheetState();
}

class _SpendGiftCardsSheetState extends State<SpendGiftCardsSheet> {
  static const _brands = [
    _GiftCardBrand(
      name: 'Amazon',
      description: 'Shopping & everyday essentials',
      icon: Icons.shopping_bag_outlined,
      color: Color(0xFFFFA726),
    ),
    _GiftCardBrand(
      name: 'Flipkart',
      description: 'India-wide online shopping',
      icon: Icons.local_mall_outlined,
      color: Color(0xFF2874F0),
    ),
    _GiftCardBrand(
      name: 'Swiggy',
      description: 'Food delivery & dining',
      icon: Icons.delivery_dining,
      color: Color(0xFFFF7A24),
    ),
    _GiftCardBrand(
      name: 'Zomato',
      description: 'Meals and restaurant orders',
      icon: Icons.restaurant_outlined,
      color: Color(0xFFE23744),
    ),
    _GiftCardBrand(
      name: 'Mobile Recharge',
      description: 'Top up a prepaid phone',
      icon: Icons.phone_android,
      color: Color(0xFF7C3AED),
    ),
  ];

  int _selectedBrandIndex = 0;
  bool _launching = false;

  Future<void> _openProvider() async {
    final brand = _brands[_selectedBrandIndex];
    final path = brand.name == 'Amazon'
        ? '/in/en/gift-cards/amazon-in/'
        : '/in/en/gift-cards/';
    // TODO: Insert Bitrefill/Onramp Partner ID.
    final uri = Uri.https('www.bitrefill.com', path);

    setState(() => _launching = true);
    try {
      if (!await launchUrl(uri, mode: LaunchMode.externalApplication)) {
        _showError('Could not open Bitrefill. Please try again.');
      }
    } catch (error) {
      _showError('Could not open Bitrefill: $error');
    } finally {
      if (mounted) setState(() => _launching = false);
    }
  }

  void _showError(String message) {
    if (!mounted) return;
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(
        content: Text(message),
        backgroundColor: const Color(0xFFEF4444),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final selectedBrand = _brands[_selectedBrandIndex];
    return Container(
      height: MediaQuery.of(context).size.height * 0.84,
      decoration: BoxDecoration(
        color: const Color(0xFF070A10),
        borderRadius: const BorderRadius.vertical(top: Radius.circular(24)),
        border: Border.all(color: Colors.white12),
      ),
      child: SafeArea(
        top: false,
        child: Padding(
          padding: EdgeInsets.fromLTRB(
            18,
            12,
            18,
            MediaQuery.of(context).viewInsets.bottom + 16,
          ),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Center(
                child: Container(
                  width: 40,
                  height: 4,
                  decoration: BoxDecoration(
                    color: Colors.white24,
                    borderRadius: BorderRadius.circular(4),
                  ),
                ),
              ),
              const SizedBox(height: 18),
              Row(
                children: [
                  Container(
                    width: 42,
                    height: 42,
                    decoration: BoxDecoration(
                      color: const Color(0xFF7C3AED).withValues(alpha: 0.16),
                      borderRadius: BorderRadius.circular(13),
                    ),
                    child: const Icon(
                      Icons.card_giftcard,
                      color: Color(0xFFA78BFA),
                    ),
                  ),
                  const SizedBox(width: 12),
                  const Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          'Spend Crypto',
                          style: TextStyle(
                            color: Colors.white,
                            fontSize: 18,
                            fontWeight: FontWeight.w700,
                          ),
                        ),
                        SizedBox(height: 3),
                        Text(
                          'Gift cards and mobile top-ups',
                          style: TextStyle(
                            color: Color(0xFF9CA3AF),
                            fontSize: 12,
                          ),
                        ),
                      ],
                    ),
                  ),
                  IconButton(
                    tooltip: 'Close',
                    onPressed: () => Navigator.of(context).pop(),
                    icon: const Icon(Icons.close, color: Colors.white70),
                  ),
                ],
              ),
              const SizedBox(height: 18),
              const Text(
                'POPULAR BRANDS',
                style: TextStyle(
                  color: Color(0xFF9CA3AF),
                  fontSize: 10,
                  fontWeight: FontWeight.w700,
                  letterSpacing: 1.1,
                ),
              ),
              const SizedBox(height: 10),
              Expanded(
                child: GridView.builder(
                  itemCount: _brands.length,
                  gridDelegate: const SliverGridDelegateWithFixedCrossAxisCount(
                    crossAxisCount: 2,
                    crossAxisSpacing: 10,
                    mainAxisSpacing: 10,
                    childAspectRatio: 1.55,
                  ),
                  itemBuilder: (context, index) {
                    final brand = _brands[index];
                    final selected = index == _selectedBrandIndex;
                    return Material(
                      color: Colors.transparent,
                      borderRadius: BorderRadius.circular(16),
                      child: InkWell(
                        onTap: () =>
                            setState(() => _selectedBrandIndex = index),
                        borderRadius: BorderRadius.circular(16),
                        child: Ink(
                          padding: const EdgeInsets.all(12),
                          decoration: BoxDecoration(
                            color: const Color(0xFF131A2A),
                            borderRadius: BorderRadius.circular(16),
                            border: Border.all(
                              color: selected
                                  ? const Color(0xFF10B981)
                                  : Colors.white10,
                              width: selected ? 1.5 : 1,
                            ),
                          ),
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.start,
                            mainAxisAlignment: MainAxisAlignment.spaceBetween,
                            children: [
                              Row(
                                children: [
                                  Icon(brand.icon,
                                      color: brand.color, size: 20),
                                  const Spacer(),
                                  if (selected)
                                    const Icon(
                                      Icons.check_circle,
                                      color: Color(0xFF10B981),
                                      size: 16,
                                    ),
                                ],
                              ),
                              Column(
                                crossAxisAlignment: CrossAxisAlignment.start,
                                children: [
                                  Text(
                                    brand.name,
                                    maxLines: 1,
                                    overflow: TextOverflow.ellipsis,
                                    style: const TextStyle(
                                      color: Colors.white,
                                      fontSize: 13,
                                      fontWeight: FontWeight.w700,
                                    ),
                                  ),
                                  const SizedBox(height: 3),
                                  Text(
                                    brand.description,
                                    maxLines: 2,
                                    overflow: TextOverflow.ellipsis,
                                    style: const TextStyle(
                                      color: Color(0xFF9CA3AF),
                                      fontSize: 10,
                                    ),
                                  ),
                                ],
                              ),
                            ],
                          ),
                        ),
                      ),
                    );
                  },
                ),
              ),
              const SizedBox(height: 12),
              Text(
                'Selected: ${selectedBrand.name} · provider catalog availability varies by region',
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: const TextStyle(
                  color: Color(0xFF9CA3AF),
                  fontSize: 11,
                ),
              ),
              const SizedBox(height: 10),
              SizedBox(
                width: double.infinity,
                height: 50,
                child: ElevatedButton.icon(
                  onPressed: _launching ? null : _openProvider,
                  icon: _launching
                      ? const SizedBox(
                          width: 16,
                          height: 16,
                          child: CircularProgressIndicator(
                            strokeWidth: 2,
                            color: Color(0xFF070A10),
                          ),
                        )
                      : const Icon(Icons.open_in_new, size: 17),
                  label: Text(
                    _launching
                        ? 'Opening Bitrefill…'
                        : 'Browse gift cards on Bitrefill',
                  ),
                  style: ElevatedButton.styleFrom(
                    backgroundColor: const Color(0xFF10B981),
                    foregroundColor: const Color(0xFF070A10),
                    shape: RoundedRectangleBorder(
                      borderRadius: BorderRadius.circular(14),
                    ),
                  ),
                ),
              ),
              const SizedBox(height: 8),
              const Text(
                'You’ll complete payment securely with the provider.',
                textAlign: TextAlign.center,
                style: TextStyle(color: Colors.white38, fontSize: 10),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _GiftCardBrand {
  const _GiftCardBrand({
    required this.name,
    required this.description,
    required this.icon,
    required this.color,
  });

  final String name;
  final String description;
  final IconData icon;
  final Color color;
}
